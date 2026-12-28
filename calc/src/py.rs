//! main.rs からの純移動(2026-08-06 の分割)。挙動は変えない。

use crate::*;

/// PY の引数を Python の書き方(リテラル)にする。
/// 自前の関数の表(モジュール名 → (関数名, 説明) の並び)。
type OwnFuncTable = HashMap<String, Vec<(String, String)>>;
/// シートごとの呼び出し(シート番号, (置き場, 関数名, 引数) の並び)。
type CallsPerSheet = (usize, Vec<(String, String, Vec<book::calc::PyArg>)>);
/// シートごとの式の呼び出し(シート番号, (置き場, 式, 関数名, 引数) の並び)。
type FormulaCallsPerSheet = (usize, Vec<(String, String, String, Vec<book::calc::PyArg>)>);
/// 差し込みの1仕事(置き場, (場所, 中身) の並び, 右下)。
type MergeJob = (Pos, Vec<(Pos, String)>, Pos);

pub(crate) fn py_literal(v: &book::Value) -> String {
    match v {
        book::Value::Number(n) => format!("{n}"),
        book::Value::Bool(b) => (if *b { "True" } else { "False" }).into(),
        book::Value::Empty => "none".into(),
        // A moment with a zone arrives as an aware datetime in that zone
        book::Value::Zoned { unix, zone, .. } => format!("_jo_dt({unix}, {zone:?})"),
        v => format!("{:?}", v.display()), // Rust の {:?} は Python でも読める逃がし
    }
}

/// The script for @計算. It puts the binder on `sys.path`, imports each module
/// (`macros.計算` and the like) by name, evaluates every PY cell and writes the
/// results with separators (\x1c cell / \x1e row / \x1f column).
/// `mods` are module names, `calls` are (cell A1, module, function, arguments).
pub(crate) fn build_udf_script(
    binder: Option<&std::path::Path>,
    mods: &[String],
    calls: &[(String, String, String, Vec<book::calc::PyArg>)],
    out_path: &std::path::Path,
) -> String {
    let mut defs = String::new();
    if let Some(b) = binder {
        defs.push_str(&format!("sys.path.insert(0, {:?})\n", b.to_string_lossy()));
    }
    for name in mods {
        defs.push_str(&format!("_jo_mod({name:?})\n"));
    }
    let mut body = String::new();
    for (cell, module, fname, args) in calls {
        let mut lit_args = Vec::new();
        for a in args {
            match a {
                book::calc::PyArg::One(v) => lit_args.push(py_literal(v)),
                book::calc::PyArg::Rect(cols, vs) => {
                    let cols = (*cols as usize).max(1);
                    let rows: Vec<String> = vs
                        .chunks(cols)
                        .map(|row| {
                            format!(
                                "[{}]",
                                row.iter().map(py_literal).collect::<Vec<_>>().join(",")
                            )
                        })
                        .collect();
                    lit_args.push(format!("[{}]", rows.join(",")));
                }
            }
        }
        body.push_str(&format!(
            "_jo_emit({cell:?}, _jo_fn({module:?}, {fname:?})({args}))\n",
            cell = cell,
            module = module,
            fname = fname,
            args = lit_args.join(", ")
        ));
    }
    format!(
        concat!(
            "# aiseed calc PY (UDF) evaluation. The functions are defined in the .py files\n",
            "# of the binder (a book does not carry code: data and programs are separate files)\n",
            "import sys, importlib\n",
            "_jo_mods = {{}}\n",
            "def _jo_mod(name):\n",
            "    _jo_mods[name] = importlib.import_module(name)\n",
            "def _jo_fn(module, fname):\n",
            "    f = getattr(_jo_mods[module], fname, None)\n",
            "    if f is None:\n",
            "        raise NameError(module + ' に ' + fname + ' がありません')\n",
            "    return f\n",
            "import datetime as _jo_datetime\n",
            "def _jo_dt(unix, zone):\n",
            "    from zoneinfo import ZoneInfo\n",
            "    return _jo_datetime.datetime.fromtimestamp(unix, ZoneInfo(zone))\n",
            "def _jo_cell(v):\n",
            "    # An aware datetime goes back as its moment and zone (RFC 9557),\n",
            "    # after a mark, so that the cell gets a moment with a zone\n",
            "    if isinstance(v, _jo_datetime.datetime) and v.tzinfo is not None:\n",
            "        key = getattr(v.tzinfo, 'key', None) or 'UTC'\n",
            "        return '\\x1d' + repr(v.timestamp()) + '[' + key + ']'\n",
            "    return '' if v is None else str(v)\n",
            "{defs}\n",
            "_jo_out = []\n",
            "def _jo_emit(cell, r):\n",
            "    if not isinstance(r, (list, tuple)):\n",
            "        r = [[r]]\n",
            "    elif r and not isinstance(r[0], (list, tuple)):\n",
            "        r = [[v] for v in r]  # 1次元は縦に広げる\n",
            "    rows = ['\\x1f'.join(_jo_cell(v) for v in row) for row in r]\n",
            "    _jo_out.append(cell + '\\x1e' + '\\x1e'.join(rows))\n",
            "{body}\n",
            "open({out:?}, 'w', encoding='utf-8').write('\\x1c'.join(_jo_out))\n"
        ),
        defs = defs,
        body = body,
        out = out_path.to_string_lossy()
    )
}

/// An aware datetime a Python function returned (`\x1d<unix>[<zone>]`, see
/// `_jo_cell` in the script) as a moment with a zone. A zone Python knows
/// but chrono-tz does not is shown in UTC.
pub(crate) fn zoned_from_python(text: &str, date1904: bool) -> Option<book::Value> {
    let rest = text.strip_prefix('\u{1d}')?;
    let (unix, zone) = rest.strip_suffix(']')?.split_once('[')?;
    let unix: f64 = unix.parse().ok()?;
    let zone = if book::tz::is_zone(zone) { zone.to_string() } else { "UTC".to_string() };
    let ep = book::calc::excel_epoch(date1904) as f64;
    Some(book::Value::Zoned { unix, serial: unix / 86400.0 + ep, zone })
}

/// 台本の出力を (セル, 行×欄の文字) に戻す。
pub(crate) fn parse_udf_output(raw: &str) -> Vec<(Pos, Vec<Vec<String>>)> {
    raw.split('\u{1c}')
        .filter_map(|rec| {
            let mut it = rec.split('\u{1e}');
            let cell = Pos::parse(it.next()?)?;
            let rows: Vec<Vec<String>> = it
                .map(|r| r.split('\u{1f}').map(|v| v.to_string()).collect())
                .collect();
            (!rows.is_empty()).then_some((cell, rows))
        })
        .collect()
}

/// PY の結果をシートへ。アンカーのセルは**式を保ったまま**値を差し替え、
/// 2次元はスピル(右下へ展開)。他人のデータを潰しそうなら #SPILL! で止まる。
/// 返すのは (新しいスピルの台帳, 適用した数, 衝突した数)。
pub(crate) fn apply_py_results(
    sh: &mut book::Sheet,
    results: &[(Pos, Vec<Vec<String>>)],
    prev: &std::collections::HashMap<Pos, (u32, u32)>,
    date1904: bool,
) -> (std::collections::HashMap<Pos, (u32, u32)>, usize, usize) {
    // 前回のスピル面(アンカー以外)をまず消す(小さくなったとき古い値を残さない)
    for (anchor, (rows, cols)) in prev {
        for dr in 0..*rows {
            for dc in 0..*cols {
                if dr == 0 && dc == 0 {
                    continue;
                }
                let p = Pos::new(anchor.row + dr, anchor.col + dc);
                if let Some(c) = sh.cells.get_mut(&p) {
                    if c.formula.is_none() {
                        c.value = book::Value::Empty;
                    }
                }
            }
        }
    }
    let mut spills = std::collections::HashMap::new();
    let (mut applied, mut conflicts) = (0usize, 0usize);
    for (anchor, rows) in results {
        let (nr, nc) = (rows.len() as u32, rows.iter().map(|r| r.len()).max().unwrap_or(1) as u32);
        // 衝突検査(アンカー以外に、中身か式のあるセルが居ないか)
        let mut blocked = false;
        for dr in 0..nr {
            for dc in 0..nc {
                if dr == 0 && dc == 0 {
                    continue;
                }
                let p = Pos::new(anchor.row + dr, anchor.col + dc);
                if let Some(c) = sh.cells.get(&p) {
                    let was_prev_spill = prev
                        .get(anchor)
                        .is_some_and(|(pr, pc)| dr < *pr && dc < *pc);
                    if c.formula.is_some() || (!c.value.is_empty() && !was_prev_spill) {
                        blocked = true;
                    }
                }
            }
        }
        let put = |sh: &mut book::Sheet, p: Pos, text: &str| {
            let fmt = sh.get(p).map(|c| c.fmt.clone()).unwrap_or_default();
            let formula = sh.get(p).and_then(|c| c.formula.clone());
            let value = if text.is_empty() {
                book::Value::Empty
            } else if let Some(v) = zoned_from_python(text, date1904) {
                v
            } else if let Ok(n) = text.parse::<f64>() {
                book::Value::Number(n)
            } else {
                book::Value::Text(text.to_string())
            };
            sh.set(p, book::Cell { formula, value, fmt });
        };
        if blocked {
            let fmt = sh.get(*anchor).map(|c| c.fmt.clone()).unwrap_or_default();
            let formula = sh.get(*anchor).and_then(|c| c.formula.clone());
            sh.set(
                *anchor,
                book::Cell {
                    formula,
                    value: book::Value::Error("#SPILL!".into()),
                    fmt,
                },
            );
            conflicts += 1;
            continue;
        }
        for (dr, row) in rows.iter().enumerate() {
            for (dc, text) in row.iter().enumerate() {
                put(sh, Pos::new(anchor.row + dr as u32, anchor.col + dc as u32), text);
            }
        }
        if nr > 1 || nc > 1 {
            spills.insert(*anchor, (nr, nc));
        }
        applied += 1;
    }
    (spills, applied, conflicts)
}

pub(crate) use pyrun::{
    cage_work_dir, find_python, CHART_PY, CSV_PY,
};

/// pyrun の答えを従来の文言(訳つき)に写す包み。呼び出し側を変えない
pub(crate) fn run_with_timeout(
    cmd: &mut std::process::Command,
    secs: u64,
) -> Result<(bool, String, String), String> {
    pyrun::run_with_timeout(cmd, secs).map_err(|e| match e {
        pyrun::RunErr::Spawn(e) => format!("Python が起動できません: {e}"),
        pyrun::RunErr::Timeout(s) => {
            ui::tf!("stopped_after_seconds_endless", s).to_string()
        }
        pyrun::RunErr::Wait(e) => e,
    })
}

/// **1回ごとの作業場**(2026-08-21)。
///
/// 前は `jo-<種類>-<プロセス番号>` の1つを使い回していました。**同時に
/// 2つ走ると同じファイルを取り合います** — 「すべて更新」は開いている
/// ピボットを全部いっぺんに走らせるので、片方の答えがもう片方に入り、
/// *黙って値が壊れます*。試験を1本足したときに実際に出ました
/// (筆記具の合計 150 のはずが、隣の試験の 300 になった)。
///
/// 番号は増えるだけの数え札です。時刻や乱数は使いません — 同じ入力から
/// 同じ物が出る方が、後から追いかけやすいためです。
pub(crate) fn workdir(name: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static INDEX_OF: AtomicU64 = AtomicU64::new(0);
    let n = INDEX_OF.fetch_add(1, Ordering::Relaxed);
    pyrun::private_tmp().join(format!("jo-{name}-{}-{n}", std::process::id()))
}

/// Removes a work folder when dropped, so every return path of a background
/// task (success and error) cleans up after the last read of its files.
pub(crate) struct CleanOnDrop(pub(crate) std::path::PathBuf);

impl Drop for CleanOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone)]
pub(crate) struct ImportPend {
    pub path: std::path::PathBuf,
    /// IMPORT_ENCS の添字
    pub enc: usize,
    /// IMPORT_DELIMS の添字
    pub delim: usize,
    /// 「その他」の区切り(1文字)
    pub custom: String,
    pub dest: Pos,
    /// いまの設定で読んだ全行(取り込むときはこれを流し込む)
    pub grid: Vec<Vec<String>>,
    /// Python が実際に使った(文字コード, 区切り)— 自動のときの報告
    pub used: (String, String),
    /// **PDF から取った表**(ページ番号, 取り方, セル)。空 = PDF ではない。
    /// 取り方は「罫線」か「文字の位置」で、**そのまま画面に出します** —
    /// 推し量って取った表を、正確に取れた表と同じ顔で出さないためです
    pub pdf: Vec<(u32, String, Vec<Vec<String>>)>,
    /// いま見ている表(`pdf` の添字)
    pub pdf_at: usize,
}

/// 文字コードの選択肢(鍵, 見せる名前, Python に渡す名前)。
/// 符号化の名前(UTF-8 など)は**固有名詞なので訳さない** — 鍵と見出しが同じ
pub(crate) fn import_encs() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        crate::util::row(ui::item!("automatic"), "auto"),
        ("UTF-8", "UTF-8", "utf-8-sig"),
        ("Shift_JIS(CP932)", "Shift_JIS(CP932)", "cp932"),
        ("Latin-1", "Latin-1", "latin-1"),
    ]
}

/// 区切りの選択肢(鍵, 見せる名前, 実体)。「その他」はパネルで1文字を聞く。
/// **実体は訳さない** — `その他` は分岐の合図として読まれる
pub(crate) fn import_delims() -> Vec<(&'static str, &'static str, &'static str)> {
    use crate::util::row;
    vec![
        row(ui::item!("automatic"), "auto"),
        row(ui::item!("comma"), ","),
        row(ui::item!("tab"), "\t"),
        row(ui::item!("semicolon"), ";"),
        row(ui::item!("colon"), ":"),
        row(ui::item!("space"), " "),
        row(ui::item!("other"), "その他"),
    ]
}

/// Builds the Command that runs inside the sandbox. Where none can be built
/// (no bwrap, macOS, Windows) it returns a plain Python: a macro the user put in
/// the binder still runs there (it is not code that travelled from elsewhere).
///
/// What the sandbox shows:
/// * read-only: the `.venv` of the binder and of the user, the folders that
///   `pip install -e` points at, the folder of the Python in use
/// * read-write: the work folder `dir`, the folder of the macro's own socket
///   `sock` (a macro writes its open book through that socket and nothing else;
///   a cell function gets none) and, when `write_binder` is set, the binder (a
///   macro the user pressed writes its output files there; a cell function only
///   reads it). Nothing wider than the binder is opened.
///
/// With a socket the command gets the environment variable `OFFICEWORK_SOCK`.
pub(crate) fn caged_or_plain(
    py: &std::path::Path,
    dir: &std::path::Path,
    binder: Option<&std::path::Path>,
    write_binder: bool,
    sock: Option<&ops::MacroSock>,
) -> std::process::Command {
    let rw: Vec<std::path::PathBuf> = sock.map(|s| vec![s.dir().to_path_buf()]).unwrap_or_default();
    let mut c = pyrun::binder_command(py, dir, binder, write_binder, &rw);
    if let Some(s) = sock {
        c.env("OFFICEWORK_SOCK", s.path());
    }
    c
}

/// The command that runs the cell functions of a sheet: the binder is read-only
/// and no socket is shown or named (`XDG_RUNTIME_DIR` is removed, so the plain
/// Python fallback, which inherits the environment, does not find the app
/// socket either). A function only returns a value.
pub(crate) fn udf_command(
    py: &std::path::Path,
    dir: &std::path::Path,
    binder: Option<&std::path::Path>,
) -> std::process::Command {
    let mut c = caged_or_plain(py, dir, binder, false, None);
    c.env_remove("XDG_RUNTIME_DIR");
    c
}

/// The Command that runs an entry's script: the script is written into the
/// work folder `dir`, and the command is the sandbox of [`caged_or_plain`].
/// The binder is shown read-write (a macro writes output files there); the
/// sandbox hides the home folder, so without it `import` fails. `sock` is the
/// socket of this macro run, if one could be opened.
pub(crate) fn entry_command(
    dir: &std::path::Path,
    script: &str,
    binder: Option<&std::path::Path>,
    sock: Option<&ops::MacroSock>,
) -> Result<std::process::Command, String> {
    let py_path = dir.join("plugin.py");
    std::fs::write(&py_path, script).map_err(|e| e.to_string())?;
    let py = find_python();
    let mut c = caged_or_plain(&py, dir, binder, true, sock);
    c.arg(&py_path);
    Ok(c)
}

/// The binder as code: the folder whose macros are in use, which is the open
/// folder once the user trusted it. None while no folder is known (an unsaved
/// document) or while the folder is not trusted: the lists are empty then. The
/// declarations, the `.venv` and `sys.path` come from this folder only.
pub(crate) fn binder() -> Option<PathBuf> {
    pyrun::trusted_work_dir().filter(|d| d.is_dir())
}

/// The binder as data: the open folder, trusted or not. A macro the user pressed
/// writes its files there, and the sandbox shows it.
pub(crate) fn data_dir() -> Option<PathBuf> {
    pyrun::work_dir().filter(|d| d.is_dir())
}

/// What the status line says when there is no binder to use: the macros of the
/// open folder are stopped, or no folder is known yet.
pub(crate) fn no_binder_message() -> String {
    if pyrun::stopped_work_dir().is_some() {
        ui::t!("macros_folder_stopped").to_string()
    } else {
        ui::t!("macros_save_document_first").to_string()
    }
}

/// UDF の登録簿。**大文字にした関数名** → その名前を持つ (モジュール, 実際の名前)。
/// 字句解析が ASCII を大文字にするので、こちらも大文字で引く(日本語はそのまま)。
static UDF_MAP: std::sync::RwLock<Option<OwnFuncTable>> =
    std::sync::RwLock::new(None);

/// Reads the `officework.funcs` entries again and builds the UDF table, giving
/// sheet the names. Returns the names that clash with a built-in function and
/// were skipped (not dropped silently). Nothing is run.
pub(crate) fn refresh_udfs() -> Vec<String> {
    let mut map: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut clash: Vec<String> = Vec::new();
    let found = pyrun::entry::discover_here();
    // **Only `officework.funcs` can be called from a formula** (2026-08-16):
    // the helpers of a macro are not functions of the sheet
    for e in found.group(pyrun::entry::FUNCS) {
        let up = e.name.to_ascii_uppercase();
        // A built-in name is not given up (overwriting SUM would break a form)
        if up == "PY" || crate::funcs::FUNCS.iter().any(|x| x.name == up) {
            clash.push(e.name.clone());
            continue;
        }
        map.entry(up).or_default().push((e.module.clone(), e.attr.clone()));
    }
    book::calc::set_udf_names(map.keys().cloned());
    if let Ok(mut g) = UDF_MAP.write() {
        *g = Some(map);
    }
    clash
}

/// What the binder looked like the last time: the pyproject.toml and the files
/// of its entries. **The time of a folder is not enough** — rewriting a `.py`
/// does not move it.
static PLUGINS_SEEN: std::sync::Mutex<Option<Vec<(PathBuf, u64, std::time::SystemTime)>>> =
    std::sync::Mutex::new(None);

/// Builds the table again when the binder changed. Returns whether it did.
pub(crate) fn refresh_udfs_if_changed() -> bool {
    let now = pyrun::entry::shape(pyrun::trusted_work_dir().as_deref());
    let Ok(mut last) = PLUGINS_SEEN.lock() else { return false };
    let (first, changed) = note_plugins(&mut last, now);
    drop(last);
    if first {
        // The first look only builds the table and records what it saw: a book that was
        // opened before it is not calculated again for that (see `start_udf_watch`)
        refresh_udfs();
        return false;
    }
    if changed {
        refresh_udfs();
    }
    changed
}

/// Records what the binder looks like now. Returns (this is the first look, it changed since
/// the last look). The first look is not a change: nothing was calculated with another table.
fn note_plugins(
    last: &mut Option<Vec<(PathBuf, u64, std::time::SystemTime)>>,
    now: Vec<(PathBuf, u64, std::time::SystemTime)>,
) -> (bool, bool) {
    match last {
        None => {
            *last = Some(now);
            (true, false)
        }
        Some(l) if *l == now => (false, false),
        Some(l) => {
            *l = now;
            (false, true)
        }
    }
}

/// UDF の見張り。200ms ごとに (1) plugins が変わっていないか
/// (2) 引数が変わっていないか を見て、要れば裏で計算し直す。
pub(crate) fn start_udf_watch(view: gpui::Entity<Calc>, cx: &mut gpui::App) {
    cx.spawn(async move |cx| {
        let mut first = true;
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(200))
                .await;
            let first_look = std::mem::replace(&mut first, false);
            view.update(cx, |calc, cx| {
                // The first look is not a change; a book opened before it that calls a
                // function of the table is calculated once now that the table exists
                let changed = refresh_udfs_if_changed();
                // plugins が変われば、式の見え方(どれが UDF か)も、関数の
                // 中身も変わる。**指紋を捨てて計算し直させる** — 引数が同じ
                // ままでも、関数の中身が変わっていれば答えは変わるため
                if changed || (first_look && calc.has_udf_cells()) {
                    calc.after_udfs_changed();
                    cx.notify();
                }
                // リボンに置いたマクロも見る。**別の置き場なので別に見る** —
                // .py を足したのに次に起こすまでボタンが出ない、では手が止まる
                if ui::ribbon::refresh_user_cmds() {
                    cx.notify();
                }
                calc.udf_tick(cx);
            });
        }
    })
    .detach();
}

/// Ties a name written in a formula to an `officework.funcs` entry. Returns
/// (module, attribute). When there is none, it says so (no silent choice).
pub(crate) fn resolve_udf(name: &str) -> Result<(String, String), String> {
    let hits: Vec<(String, String)> = UDF_MAP
        .read()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&name.to_ascii_uppercase()).cloned()))
        .unwrap_or_default();
    match hits.len() {
        0 => Err(format!("「{name}」の定義が officework.funcs にありません")),
        1 => Ok(hits[0].clone()),
        _ => Err(format!(
            "「{name}」が {} にあります",
            hits.iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>().join(" と ")
        )),
    }
}

impl Calc {
    /// The cells that call a Python function are computed again after the table
    /// of functions changed. The fingerprints go, so that a function whose body
    /// changed is run even when its arguments did not.
    pub(crate) fn after_udfs_changed(&mut self) {
        // Only a book with a formula that calls a function of the table can change
        if self.has_udf_cells() {
            crate::recalc_all(&mut self.book);
        }
        self.udf_stamp.clear();
    }

    /// Whether some formula calls a function of the table (`=集計(A1:B9)`).
    pub(crate) fn has_udf_cells(&self) -> bool {
        self.book.sheets.iter().any(|sh| {
            sh.cells.values().any(|c| c.formula.as_ref().is_some_and(|f| book::calc::is_py_formula(f)))
        })
    }

    /// The notice "the macros of this folder are stopped": the folder to show it
    /// for, unless the user closed it for this folder in this window. A closed
    /// notice comes back when a new macro was refused after the close.
    pub(crate) fn folder_notice(&self) -> Option<PathBuf> {
        let d = pyrun::stopped_work_dir()?;
        match &self.folder_notice_closed {
            Some((c, n)) if *c == d && *n == pyrun::refusals() => None,
            _ => Some(d),
        }
    }

    /// The close mark of the notice.
    pub(crate) fn close_folder_notice(&mut self) {
        self.folder_notice_closed = pyrun::stopped_work_dir().map(|d| (d, pyrun::refusals()));
    }

    /// The button of the notice: trusts the open folder and makes the lists
    /// follow at once (the cell functions, the ribbon buttons, the dialog).
    pub(crate) fn trust_open_folder(&mut self, cx: &mut Context<Self>) {
        let Some(d) = pyrun::stopped_work_dir() else { return };
        match pyrun::trust::trust(&d) {
            Ok(()) => {
                self.status = ui::tf!("folder_trusted", d.display().to_string()).into();
                refresh_udfs();
                self.after_udfs_changed();
                ui::ribbon::refresh_user_cmds();
                if let Some(dlg) = self.macro_dlg.as_mut() {
                    // The lists of the open dialog are read again, keeping what
                    // was edited and not saved
                    dlg.reload_from(binder());
                }
            }
            Err(e) => self.status = e.into(),
        }
        cx.notify();
    }

    /// Opens the macros dialog (View > Macros), on the macro `select` when
    /// that name is given. The lists are read from the binder; the dialog is
    /// the one writer uses too (`ui::macrodlg`).
    pub(crate) fn open_macros(&mut self, select: Option<&str>, cx: &mut Context<Self>) {
        let _ = cx;
        self.prompt = None;
        self.ensure_binder();
        let mut d = ui::macrodlg::MacroDialog::open(true, binder());
        if let Some(name) = select.filter(|n| !n.is_empty()) {
            match d.items.iter().position(|i| i.name == name) {
                Some(i) => d.sel = Some(i),
                None => self.status = ui::tf!("there_no_py_files", name, binder().map(|b| b.display().to_string()).unwrap_or_default()).into(),
            }
        }
        self.macro_dlg = Some(d);
    }

    /// A document opened by its path and no folder opened: its own folder is the
    /// binder (the macros live in the document's folder).
    pub(crate) fn ensure_binder(&self) {
        if data_dir().is_none() {
            if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()).filter(|d| d.is_dir()) {
                pyrun::set_work_dir(Some(dir.to_path_buf()));
            }
        }
    }

    /// One press or key of the dialog.
    pub(crate) fn macro_act(&mut self, a: ui::macrodlg::Act, cx: &mut Context<Self>) {
        let fx = self.macro_dlg.as_mut().map(|d| d.act(a)).unwrap_or_default();
        self.macro_effects(fx, cx);
    }

    /// `md:…` of the API's `press`: a part of the dialog by name (checks only)
    pub(crate) fn macro_drive(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(d) = self.macro_dlg.as_mut() else {
            self.status = "the macros dialog is not open".into();
            return;
        };
        match ui::macrodlg::drive(d, id) {
            Ok(fx) => self.macro_effects(fx, cx),
            Err(e) => self.status = e.into(),
        }
    }

    pub(crate) fn macro_key_escape(&mut self, cx: &mut Context<Self>) {
        let fx = self.macro_dlg.as_mut().map(|d| d.escape()).unwrap_or_default();
        self.macro_effects(fx, cx);
    }

    /// Does what the dialog asked of the application.
    pub(crate) fn macro_effects(&mut self, fx: Vec<ui::macrodlg::Eff>, cx: &mut Context<Self>) {
        use ui::macrodlg::Eff;
        for e in fx {
            match e {
                Eff::Close => self.macro_dlg = None,
                Eff::Status(s) => self.status = s.into(),
                Eff::Saved => {
                    // The lists of the ribbon and of the cells read the folder again
                    ribbon::refresh_user_cmds();
                    // This look takes the change away from the watcher (`start_udf_watch`), so
                    // the cells that call the functions are calculated again here
                    if refresh_udfs_if_changed() {
                        self.after_udfs_changed();
                    }
                }
                Eff::Run { entry, debug } => {
                    self.run_entry(&entry.module, &entry.attr, &entry.name, Some(debug), cx)
                }
            }
        }
    }

    /// 選んだ範囲を matplotlib で棒グラフにして、シートに浮かべる。
    /// 1列目が項目名、残りの列が系列(先頭行が文字なら系列名)。
    /// Python は別のスレッドで回す(メインスレッドを塞がない — ダイアログと同じ作法)。
    pub(crate) fn insert_chart(&mut self, a: Pos, b: Pos, cx: &mut Context<Self>) {
        self.insert_chart_kind(a, b, "bar", cx);
    }

    /// 推奨グラフ。選んだ範囲の形を見て、合う種類を一覧に並べます。
    /// 選ぶと [`Self::insert_chart_kind`] がその種類で描きます
    /// (手引き `docs/ja/commands/挿入/推奨チャートを挿入.adoc`)。
    pub(crate) fn recommend_chart(&mut self) {
        if self.anchor.is_none() {
            self.status = ui::t!("select_range_chart_first").into();
            return;
        }
        let (a, b) = self.sel_rect();
        let shape = self.range_shape(a, b);
        if shape.points == 0 {
            self.status = ui::t!("select_range_chart_first").into();
            return;
        }
        let at = self.pop_anchor();
        let items: Vec<(String, String)> = recommended_kinds(shape)
            .iter()
            .map(|k| (k.to_string(), crate::chartgal::kind_tip(k).to_string()))
            .collect();
        self.pick_note = Some(ui::t!("chart_types_fit_selection").into());
        self.pick_kind = "chart-kind-pick";
        self.pick = Some((items, at));
    }

    /// Draws the type picked in the chart gallery or the recommended chart list. `v` is the
    /// kind id of the tile (`line-marker` and the like). Enter and a click both pass the key
    /// (`pick_confirm`).
    pub(crate) fn insert_chart_picked(&mut self, v: &str, cx: &mut Context<Self>) {
        let Some(kind) = crate::chartgal::all_kinds().into_iter().find(|k| *k == v) else {
            return;
        };
        if self.anchor.is_none() {
            self.status = ui::t!("select_range_chart_first").into();
            return;
        }
        let (a, b) = self.sel_rect();
        self.insert_chart_kind(a, b, kind, cx);
    }

    /// 選んだ範囲の形を測る(推奨グラフの判断の材料)。
    /// 1列目は項目名、2列目からが系列。先頭行に文字があれば見出し行
    pub(crate) fn range_shape(&self, a: Pos, b: Pos) -> RangeShape {
        let sh = self.sheet();
        let header = (a.col + 1..=b.col).any(|c| {
            matches!(crate::util::shown(sh, Pos::new(a.row, c)).map(|x| x.value.clone()), Some(book::Value::Text(_)))
        });
        let r0 = if header { a.row + 1 } else { a.row };
        let rows: Vec<u32> = (r0..=b.row).collect();
        let first: Vec<Option<std::borrow::Cow<book::Cell>>> =
            rows.iter().map(|r| crate::util::shown(sh, Pos::new(*r, a.col))).collect();
        let first_col_numeric = !first.is_empty()
            && first.iter().all(|c| matches!(c.as_ref().map(|x| &x.value), Some(book::Value::Number(_))));
        // 日付の表示形式か、4桁の年か、「4月」のような月の字なら時系列
        let first_col_time = !first.is_empty()
            && first.iter().all(|c| match c {
                Some(x) => {
                    let t = x.value.display();
                    x.fmt.number_format.as_deref().is_some_and(|f| {
                        f.contains('y') || f.contains('m') || f.contains('d')
                    }) || looks_like_time_label(&t)
                }
                None => false,
            });
        let mut has_negative = false;
        for c in a.col + 1..=b.col {
            for r in &rows {
                if let Some(x) = crate::util::shown(sh, Pos::new(*r, c)) {
                    if matches!(x.value, book::Value::Number(n) if n < 0.0) {
                        has_negative = true;
                    }
                }
            }
        }
        RangeShape {
            points: rows.len(),
            series: (b.col.saturating_sub(a.col)) as usize,
            first_col_numeric,
            first_col_time,
            has_negative,
        }
    }

    /// 種類を指して差し込む。予測シートは折れ線を使います
    pub(crate) fn insert_chart_kind(
        &mut self,
        a: Pos,
        b: Pos,
        kind: &'static str,
        cx: &mut Context<Self>,
    ) {
        let sh = self.sheet();
        // 先頭行が見出しか(項目列以外に文字があるか)
        let header = (a.col + 1..=b.col).any(|c| {
            matches!(
                crate::util::shown(sh, Pos::new(a.row, c)).map(|x| x.value.clone()),
                Some(book::Value::Text(_))
            )
        });
        let r0 = if header { a.row + 1 } else { a.row };
        let labels: Vec<String> = (r0..=b.row)
            .map(|r| {
                let v = crate::util::shown(sh, Pos::new(r, a.col)).map(|x| x.value.display()).unwrap_or_default();
                if v.is_empty() { (r + 1).to_string() } else { v }
            })
            .collect();
        let mut series = Vec::new();
        for c in a.col + 1..=b.col {
            let name = if header {
                crate::util::shown(sh, Pos::new(a.row, c)).map(|x| x.value.display()).unwrap_or_default()
            } else {
                col_name(c)
            };
            let values: Vec<Option<f64>> = (r0..=b.row)
                .map(|r| match crate::util::shown(sh, Pos::new(r, c)) {
                    // **空は空のまま渡す**(折れ線が谷にならないように)。
                    // 棒のときは 0 として描かれます
                    None => None,
                    Some(x) if matches!(x.value, book::Value::Empty) => None,
                    Some(x) => Some(x.value.as_number()),
                })
                .collect();
            series.push((name, values));
        }
        if labels.is_empty() || series.is_empty() {
            self.status = ui::t!("select_range_chart_first").into();
            return;
        }
        // JSON は手で組む(依存を増やさない。文字列は最小の逃がし)
        let esc = |t: &str| t.replace('\\', "\\\\").replace('"', "\\\"");
        let dir = workdir("chart");
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join("chart.png");
        let font = typeset::font::for_document(None)
            .ok()
            .map(|(fam, _)| fam.path.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut json = String::from("{\"labels\":[");
        json.push_str(&labels.iter().map(|l| format!("\"{}\"", esc(l))).collect::<Vec<_>>().join(","));
        json.push_str("],\"series\":[");
        json.push_str(
            &series
                .iter()
                .map(|(n, vs)| {
                    format!(
                        "{{\"name\":\"{}\",\"values\":[{}]}}",
                        esc(n),
                        vs.iter()
                            .map(|v: &Option<f64>| match v {
                                Some(x) => x.to_string(),
                                None => "null".into(),
                            })
                            .collect::<Vec<_>>()
                            .join(",")
                    )
                })
                .collect::<Vec<_>>()
                .join(","),
        );
        json.push_str(&format!(
            "],\"kind\":\"{}\",\"font\":\"{}\",\"out\":\"{}\"}}",
            kind,
            esc(&font),
            esc(&out.to_string_lossy())
        ));
        // 置き場が指してあればそこへ(ピボットグラフ)。無ければ範囲の右隣
        let at = self.chart_dest.take().unwrap_or_else(|| Pos::new(a.row, b.col + 1));
        self.status = ui::t!("drawing_chart").into();
        let task = cx.background_executor().spawn(async move {
            let _clean = CleanOnDrop(dir.clone());
            let json_path = dir.join("chart.json");
            let py_path = dir.join("chart.py");
            std::fs::write(&json_path, json).map_err(|e| e.to_string())?;
            std::fs::write(&py_path, CHART_PY).map_err(|e| e.to_string())?;
            let o = std::process::Command::new(find_python())
                .arg(&py_path)
                .arg(&json_path)
                .output()
                .map_err(|e| format!("Python が起動できません: {e}"))?;
            if !o.status.success() {
                let err = String::from_utf8_lossy(&o.stderr);
                let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("原因不明");
                return Err(if err.contains("No module named") {
                    format!("matplotlib がありません({last})。次で入ります:\n  {}",
                            pyrun::pip_hint("matplotlib"))
                } else {
                    format!("グラフが描けません: {last}")
                });
            }
            std::fs::read(&out).map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(data) => {
                        let (w, h) = image_px(&data).unwrap_or((640, 400));
                        this.checkpoint();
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
                            "placed_chart_goes_into",
                            at.a1()
                        )
                        .into();
                    }
                    Err(e) => this.status = e.into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// ピボットテーブルの挿入(polars が裏方)。指図(PivotDef)を組んで
    /// 回すだけ — 置き直せるように指図はブックに控える(xl/joPivot.xml)。
    pub(crate) fn insert_pivot(
        &mut self,
        pend: PivotPend,
        value: String,
        agg: &'static str,
        cx: &mut Context<Self>,
    ) {
        // 組み替え(フィールドリスト)なら、総計などの性質と場所は据え置く
        let keep = pend.replace.and_then(|i| self.book.pivots.get(i).cloned());
        let def = book::PivotDef {
            sheet: self.book.sheets[self.active].name.clone(),
            src: (pend.a, pend.b),
            rows_sel: pend.rows_sel,
            cols_sel: pend.cols_sel,
            value,
            agg: agg.to_string(),
            totals: keep.as_ref().map(|d| d.totals).unwrap_or(true), // 既定で総計(本家と同じ)
            subtotals: keep.as_ref().map(|d| d.subtotals).unwrap_or(false),
            blank_rows: keep.as_ref().map(|d| d.blank_rows).unwrap_or(false),
            compact: keep.as_ref().map(|d| d.compact).unwrap_or(false),
            dest: keep.as_ref().map(|d| d.dest).unwrap_or(pend.a), // 仮 — 置くときに決める
            size: keep.as_ref().map(|d| d.size).unwrap_or((0, 0)),
            hide: keep.as_ref().map(|d| d.hide.clone()).unwrap_or_default(),
            // 組み替えでも図は据え置く(付けた図が消えない)
            chart_at: keep.as_ref().and_then(|d| d.chart_at),
            style: keep.as_ref().map(|d| d.style.clone()).unwrap_or_default(),
            vfilter: keep.as_ref().and_then(|d| d.vfilter.clone()),
            group_by: keep.as_ref().map(|d| d.group_by.clone()).unwrap_or_default(),
            show_as: keep.as_ref().map(|d| d.show_as.clone()).unwrap_or_default(),
            sort: keep.as_ref().map(|d| d.sort.clone()).unwrap_or_default(),
            name: keep.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| {
                // 新しい名前(ピボットテーブル1, 2, …)。空きの番号を探す
                let mut n = 1;
                loop {
                    let name = format!("ピボットテーブル{n}");
                    if !self.book.pivots.iter().any(|d| d.name == name) {
                        break name;
                    }
                    n += 1;
                }
            }),
            // Rearranged fields keep the source the table had (another sheet, a named range)
            source: keep.as_ref().map(|d| d.source.clone()).unwrap_or_default(),
            source_name: keep.as_ref().map(|d| d.source_name.clone()).unwrap_or_default(),
            caption: String::new(),
            grand_caption: keep.as_ref().map(|d| d.grand_caption.clone()).unwrap_or_default(),
            subtotal_caption: keep.as_ref().map(|d| d.subtotal_caption.clone()).unwrap_or_default(),
            snap: None,
            file: None,
        };
        let mut def = def;
        if let Some(k) = keep.filter(|k| k.value == def.value && k.agg == def.agg) {
            def.caption = k.caption;
        }
        self.spawn_pivot(def, pend.replace, cx);
    }

    /// いまのシートで、この位置に置いてあるピボットの指図の番号。
    pub(crate) fn pivot_at(&self, p: Pos) -> Option<usize> {
        let name = &self.book.sheets[self.active].name;
        self.book.pivots.iter().position(|d| {
            d.sheet == *name
                && d.size.0 > 0
                && p.row >= d.dest.row
                && p.row < d.dest.row + d.size.0
                && p.col >= d.dest.col
                && p.col < d.dest.col + d.size.1
        })
    }

    /// 集計の面をセルに書く。種別で見た目を付ける(h=見出し行の色、
    /// s=小計 t=総計は太字、t は上罫線も)。
    /// tot_col = 右端が総計の列(装いを効かせる)。本家のピボットの見た目
    /// (濃い見出し行・太字の総計)に寄せる — 出力そのものがピボットだと分かる
    pub(crate) fn place_pivot_grid(
        &mut self,
        si: usize,
        at: Pos,
        grid: &[Vec<pivot::PCell>],
        kinds: &[char],
        tot_col: bool,
        style: &str,
    ) {
        // 見た目の組(スタイルギャラリー)。(見出しの地, 見出しの字, 小計の地)
        // A style of another program is kept by its name; its cells are only made bold
        let colours = match style {
            "" => Some(("4472C4", "FFFFFF", "D9E1F2")), // 既定 = 青
            "green" => Some(("548235", "FFFFFF", "E2EFDA")),
            "orange" => Some(("C55A11", "FFFFFF", "FBE5D6")),
            "grey" => Some(("595959", "FFFFFF", "EDEDED")),
            _ => None,
        };
        // The values with their types: an item that is a text stays a text even when it looks
        // like a number, so that the cells are what the saved pivot cache says
        let sheet = &mut self.book.sheets[si];
        for (dr, row) in grid.iter().enumerate() {
            for (dc, placed) in row.iter().enumerate() {
                let p = Pos::new(at.row + dr as u32, at.col + dc as u32);
                let mut cell = sheet.get(p).cloned().unwrap_or_default();
                cell.formula = None;
                cell.value = placed.value.clone();
                if placed.fmt.is_some() {
                    cell.fmt.number_format = placed.fmt.clone();
                }
                sheet.ph_set(p, None);
                sheet.set(p, cell);
            }
        }
        let w = grid.iter().map(|r| r.len()).max().unwrap_or(1) as u32;
        for (i, k) in kinds.iter().enumerate() {
            let last = kinds.len() - 1;
            for c in 0..w {
                let p = Pos::new(at.row + i as u32, at.col + c);
                let mut cell = self.book.sheets[si].cell_or_line(p);
                match k {
                    'l' | 'h' => {
                        // 見出し行の色(スタイルの色)
                        cell.fmt.bold = true;
                        if let Some((head_bg, head_fg, _)) = colours {
                            cell.fmt.fill = Some(head_bg.into());
                            cell.fmt.color = Some(head_fg.into());
                        }
                    }
                    's' => {
                        cell.fmt.bold = true;
                        if let Some((_, _, sub_bg)) = colours {
                            cell.fmt.fill = Some(sub_bg.into());
                        }
                    }
                    't' => {
                        cell.fmt.bold = true;
                        cell.fmt.borders.top = book::Edge::THIN;
                    }
                    _ => {}
                }
                // 総計の列(右端)も太字+仕切り線
                if tot_col && c == w - 1 && *k != 'h' {
                    cell.fmt.bold = true;
                    cell.fmt.borders.left = book::Edge::THIN;
                }
                // 塊の外周に薄い線(印刷でも塊が分かる)
                if i == 0 { cell.fmt.borders.top = book::Edge::THIN; }
                if i == last { cell.fmt.borders.bottom = book::Edge::THIN; }
                if c == 0 { cell.fmt.borders.left = book::Edge::THIN; }
                if c == w - 1 { cell.fmt.borders.right = book::Edge::THIN; }
                self.book.sheets[si].set(p, cell);
            }
        }
    }

    /// Aggregates as `def` says and lays out the result. `replace` is `None` for a new pivot table
    /// (a free place to the right is looked for) and `Some(i)` to lay out number `i` again where
    /// it is.
    ///
    /// Give a changed copy of the settings, and leave `book.pivots` as it is: it takes the new
    /// settings with the cells, after the step of Undo is kept. Settings written there before
    /// stayed after an Undo, and also when the new table had no room.
    pub(crate) fn spawn_pivot(
        &mut self,
        mut def: book::PivotDef,
        replace: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(si) = self.book.sheets.iter().position(|s| s.name == def.sheet) else {
            self.status = ui::tf!("no_sheet_pivots_source", def.sheet).into();
            return;
        };
        // A source that is a table or a defined name is read as it is now
        pivot::resolve_source(&self.book, &mut def);
        let (a, b) = def.src;
        // The source cannot be a large table yet (it would be read as empty)
        if self.book.sheets.iter().any(|s| s.name == def.source_sheet() && s.data.is_some()) {
            self.large_refuse();
            return;
        }
        // **集計は Rust の polars で、その場で回します**(2026-08-29 発注者
        // 「ピボットの処理は polars をつかって」)。前は Python を別プロセスで
        // 起こしていて、1万行で 145ms 待っていました。いまは 1ms です。
        // 待たないので、進み具合の札も要りません
        let built = pivot::build(&self.book, &def, &pivot_spec(&def));
        let task = std::future::ready(built);
        // Set while several pivot tables are laid out as one step of Undo, which is kept already
        let own_step = !self.pivot_one_step;
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(pivot::Built { cells: grid, kinds, snap }) => {
                        let h = grid.len() as u32;
                        let w = grid.iter().map(|r| r.len()).max().unwrap_or(1) as u32;
                        let used = |this: &Self, p: Pos| {
                            this.book.sheets[si]
                                .get(p)
                                .map(|cell| {
                                    !cell.value.display().is_empty() || cell.formula.is_some()
                                })
                                .unwrap_or(false)
                        };
                        match replace {
                            None => {
                                // 右の空きを探す(埋まっていたらさらに右へ。黙って上書きしない)
                                let mut dc = if def.source.is_empty() { b.col + 2 } else { a.col };
                                let mut tries = 0;
                                let free = loop {
                                    let occupied = (0..h).any(|r| {
                                        (0..w).any(|c| used(this, Pos::new(a.row + r, dc + c)))
                                    });
                                    if !occupied {
                                        break true;
                                    }
                                    dc += w + 1;
                                    tries += 1;
                                    if tries > 50 {
                                        break false;
                                    }
                                };
                                if !free {
                                    this.status =
                                        ui::t!("no_free_space_right").into();
                                } else {
                                    if own_step {
                                        this.checkpoint_book();
                                    }
                                    def.dest = Pos::new(a.row, dc);
                                    def.size = (h, w);
                                    let at = def.dest;
                                    let tot_col = def.totals && !def.cols_sel.is_empty();
                                    let style = def.style.clone();
                                    this.place_pivot_grid(si, at, &grid, &kinds, tot_col, &style);
                                    pivot::keep_snapshot(&mut def, snap);
                                    recalc_book(&mut this.book, si);
                                    let (value, agg) = (def.value.clone(), def.agg.clone());
                                    this.book.pivots.push(def);
                                    this.dirty = true;
                                    let pi = this.book.pivots.len() - 1;
                                    this.pivot_chart_redraw(pi, cx);
                                    // カーソルを置いた集計へ移し、ピボットテーブルの
                                    // タブを開く(本家の showPivotTab と同じ)。
                                    // 文脈タブに気づかないままにしない
                                    this.anchor = None;
                                    this.cursor = at;
                                    if let Some(ti) = ribbon::calc_tabs()
                                        .iter()
                                        .position(|t| t.cmds.iter().any(|c| c.id == "pivot-layout"))
                                    {
                                        if this.tab != ti {
                                            this.prev_tab = this.tab;
                                            this.tab = ti;
                                        }
                                    }
                                    this.sync_input();
                                    let pname = this
                                        .book
                                        .pivots
                                        .last()
                                        .map(|d| d.name.clone())
                                        .unwrap_or_default();
                                    this.status = ui::tf!(
                                        "placed_values_now_pivottable",
                                        pname,
                                        value,
                                        agg,
                                        at.a1()
                                    )
                                    .into();
                                }
                            }
                            Some(pi) => {
                                let Some(old) = this.book.pivots.get(pi).cloned() else {
                                    return;
                                };
                                let dest = old.dest;
                                let in_old = |p: Pos| {
                                    p.row >= dest.row
                                        && p.row < dest.row + old.size.0
                                        && p.col >= dest.col
                                        && p.col < dest.col + old.size.1
                                };
                                let occupied = (0..h).any(|r| {
                                    (0..w).any(|c| {
                                        let p = Pos::new(dest.row + r, dest.col + c);
                                        !in_old(p) && used(this, p)
                                    })
                                });
                                if occupied {
                                    this.status =
                                        ui::t!("grown_area_blocked_clear").into();
                                } else {
                                    if own_step {
                                        this.checkpoint_book();
                                    }
                                    for r in 0..old.size.0 {
                                        for c in 0..old.size.1 {
                                            this.book.sheets[si]
                                                .cells
                                                .remove(&Pos::new(dest.row + r, dest.col + c));
                                        }
                                    }
                                    def.dest = dest;
                                    def.size = (h, w);
                                    // 装いは**新しい指図**(def)に合わせる — old だと
                                    // 総計を入切した直後の更新で右端の太字がずれる
                                    let tot_col = def.totals && !def.cols_sel.is_empty();
                                    let style = def.style.clone();
                                    this.place_pivot_grid(si, dest, &grid, &kinds, tot_col, &style);
                                    pivot::keep_snapshot(&mut def, snap);
                                    recalc_book(&mut this.book, si);
                                    this.book.pivots[pi] = def;
                                    this.dirty = true;
                                    // **図もここで描き直します。**ピボットが
                                    // 変わったのに図が古いままだと、同じ画面に
                                    // 食い違う2つの数字が並びます
                                    this.pivot_chart_redraw(pi, cx);
                                    this.sync_input();
                                    this.status = ui::tf!(
                                        "refreshed_pivot_values_now",
                                        dest.a1()
                                    )
                                    .into();
                                }
                            }
                        }
                    }
                    Err(e) => this.status = e.into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Python in Calc(発注者提案 2026-08-04)。**コードは文書に入れない** —
    /// マクロと違い「開く=実行」の経路が無い。いまの表を一時 xlsx に写し、
    /// office_sheet(pysheet)で b(ブック)と s(いまのシート)を束縛して
    /// 利用者のコードを回し、保存されたものを読み戻して**1手として**適用する。
    pub(crate) fn run_python(&mut self, user_code: String, cx: &mut Context<Self>) {
        // 自分で打った/選んだコード: サンドボックスはかけるが網は許す(自分の道具が
        // Web から取り込むのは普通の仕事。守るのは機械のファイルの方)
        self.run_python_inner(user_code, false, true, cx);
    }

    /// sandbox=true は**必ず**bubblewrap のサンドボックスの中で回す(ブックに載っていた
    /// コード = 他人のファイル由来かもしれないもの)。サンドボックス: ネット遮断・
    /// 実ファイルは読み取り専用・ホームは不可視・書けるのは交換用の一時領域だけ。
    /// サンドボックスが無い機械では載せたコードは**実行しない**(そう言う)。
    /// 自分で打った/選んだコードも、サンドボックスがあればサンドボックスで回す(深層防御)。
    pub(crate) fn run_python_inner(
        &mut self,
        user_code: String,
        sandbox: bool,
        allow_net: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.commit() {
            return;
        }
        let dir = cage_work_dir("jo-py");
        let _ = std::fs::create_dir_all(&dir);
        let in_x = dir.join("in.xlsx");
        let out_x = dir.join("out.xlsx");
        // 実行は複製の上(失敗しても表は無傷)。原本の部品も持ち越して写す
        let original: Option<std::io::Cursor<Vec<u8>>> = self
            .path
            .as_ref()
            .and_then(|old| std::fs::read(old).ok())
            .map(std::io::Cursor::new);
        let w = std::fs::File::create(&in_x)
            .map_err(|e| e.to_string())
            .and_then(|f| {
                sheet::xlsx::write_with(&self.book, original, std::io::BufWriter::new(f))
            });
        if let Err(e) = w {
            let _ = std::fs::remove_dir_all(&dir);
            self.status = ui::tf!("cant_hand_python", e).into();
            return;
        }
        // officework は実行ファイルの隣か、pip で入れた物(HANDOVER の配り方)。
        // **エンジンは officework.sheet**(2026-08-09 に office_sheet から
        // 移した — docx / pptx が来ても同じ名前空間に入るように)
        let so_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_default();
        let so_dir2 = so_dir.clone();
        let script = format!(
            concat!(
                "import sys\n",
                "sys.path.insert(0, {so_dir:?})\n",
                "from officework import sheet as office_sheet\n",
                "b = office_sheet.Book.open({in_x:?})\n",
                "s = b[{active}]\n",
                "# ---- 利用者のコード ----\n",
                "{code}\n",
                "# ----\n",
                "b.save({out_x:?})\n"
            ),
            so_dir = so_dir.to_string_lossy(),
            in_x = in_x.to_string_lossy(),
            active = self.active,
            out_x = out_x.to_string_lossy(),
            code = user_code
        );
        self.status = ui::t!("running_python").into();
        let task = cx.background_executor().spawn(async move {
            let _clean = CleanOnDrop(dir.clone());
            let py_path = dir.join("run.py");
            std::fs::write(&py_path, script).map_err(|e| e.to_string())?;
            let py = find_python();
            // サンドボックスはあれば必ず使う(深層防御)。他所から来たかもしれないコード
            // (sandbox=true)は、サンドボックスが組めなければ実行しない
            // What it shows: the venvs of the binder and of the user, the folder next
            // to the executable, the real folders behind `.pth`, and the binder
            // itself read-only. A `pip install -e` keeps its files outside the
            // venv, and without them officework cannot be read in the sandbox
            let (mut binds, rw) = pyrun::binder_binds(&py, data_dir().as_deref(), false);
            binds.push(so_dir2);
            let mut cmd = match pyrun::caged_python_open(pyrun::cage_kind(), &py, &dir, &binds, &rw, allow_net) {
                Some(c) => c,
                // **案内は OS で変える。** 前は3つの OS すべてに
                // 「apt install bubblewrap」と出していましたが、macOS と
                // Windows にこの道具はありません。直しようのない指示を
                // 出すと、利用者は自分の操作を疑って時間を使います
                None if sandbox => {
                    return Err(if cfg!(target_os = "linux") {
                        ui::t!(
                            "cant_build_sandbox_code"
                        )
                        .to_string()
                    } else {
                        ui::t!(
                            "os_no_sandbox_code"
                        )
                        .to_string()
                    });
                }
                None => std::process::Command::new(&py),
            };
            // 時間制限つき(60秒)— サンドボックスの中の無限ループで手が塞がらない
            let (ok, out, err) = run_with_timeout(cmd.arg(&py_path), 60)?;
            let out = out.trim().to_string();
            if !ok {
                let last = err
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("原因不明")
                    .to_string();
                return Err(if err.contains("No module named 'officework'")
                    || err.contains("エンジン(_sheet)が読めません")
                {
                    ui::t!("officework_engine_missing_pip").to_string()
                } else if pyrun::userns_blocked(&err) {
                    // **bwrap の言い分は何のことか分かりません**(2026-09-05)。
                    // `Failed RTM_NEWADDR: Operation not permitted` は
                    // Ubuntu の利用者名前空間の制限で、直し方は決まっています
                    ui::t!("sandbox_blocked_by_userns").to_string()
                } else {
                    last
                });
            }
            std::fs::read(&out_x)
                .map_err(|e| format!("結果が読めません: {e}"))
                .map(|bytes| (bytes, out))
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok((bytes, out)) => {
                        match sheet::xlsx::read(std::io::Cursor::new(bytes)) {
                            Ok((mut book, rep)) => {
                                crate::recalc_opened(&mut book);
                                this.checkpoint_book();
                                this.book = book;
                                if this.active >= this.book.sheets.len() {
                                    this.active = 0;
                                }
                                // ファイルの固定枠を画面へ(sheet_ui も作り直す)
                                this.freeze_from_book();
                                this.dirty = true;
                                this.sync_input();
                                this.notes = rep
                                    .unsupported
                                    .iter()
                                    .map(|(n, c)| SharedString::from(format!("{n} × {c}")))
                                    .collect();
                                this.status = if out.is_empty() {
                                    ui::t!("python_finished_one_ctrl").into()
                                } else {
                                    let last =
                                        out.lines().last().unwrap_or_default().to_string();
                                    format!(
                                        "Python: {last}(出力{}行。変更は Ctrl+Z で戻せます)",
                                        out.lines().count()
                                    )
                                    .into()
                                };
                            }
                            Err(e) => {
                                this.status = ui::tf!("cant_read_result", e).into();
                            }
                        }
                    }
                    Err(e) => this.status = format!("Python: {e}").into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 裏で 200ms ごとに見て、UDF の引数が変わっていたら計算し直す。
    /// 指紋(sheet の py_stamp)が動いたときだけ働くので、UDF の無いブックでは
    /// 何も起きない。二重には走らせない(udf_busy)。
    pub(crate) fn udf_tick(&mut self, cx: &mut Context<Self>) {
        if self.udf_busy || self.prompt.is_some() {
            return;
        }
        // **計算し直す物があるかだけ見る。** ここで指紋を控えてはいけない —
        // 走っている最中に増えたセルまで「計算済み」になり、二度と走らない
        // (2026-08-14。表の3行目が #PY? のまま残った)
        if !self.udf_dirty() {
            return;
        }
        self.run_udfs(true, cx);
    }

    /// 引数の変わった UDF のセルがあるか(**セルごとの指紋**で見る)
    pub(crate) fn udf_dirty(&self) -> bool {
        self.book.sheets.iter().enumerate().any(|(i, sh)| {
            sh.cells.iter().any(|(p, c)| {
                c.formula.as_ref().is_some_and(|f| book::calc::is_py_formula(f))
                    && book::calc::py_cell_stamp(sh, *p)
                        != self.udf_stamp.get(&(i, *p)).copied()
            })
        })
    }

    /// UDF のセルを全部計算する(@計算 の手回し)。
    pub(crate) fn run_py_calc(&mut self, cx: &mut Context<Self>) {
        if !self.commit() {
            return;
        }
        self.run_udfs(false, cx);
    }

    /// UDF のセルを別スレッドでまとめて計算し、答えが揃ってから1手で書き戻す。
    /// 関数の定義は **綴りの .py**(ブックはコードを運ばない)。
    /// auto=true は自動の計算 — undo の節目を作らず、書きかけの印も動かさない。
    /// **サンドボックスは着せない**: 回すのは自分で plugins に置いたコードだけで、
    /// ブックから旅して来たコードではない(2026-08-09 発注者確定)。
    fn run_udfs(&mut self, auto: bool, cx: &mut Context<Self>) {
        let mut per_sheet: Vec<CallsPerSheet> =
            Vec::new();
        // 投げたセルの控え(答えが返った時、この分だけ指紋を控える)
        let mut sent: Vec<(usize, Vec<Pos>)> = Vec::new();
        for (i, sh) in self.book.sheets.iter().enumerate() {
            let mut calls = Vec::new();
            let mut cells = Vec::new();
            for (p, c) in &sh.cells {
                let Some(f) = &c.formula else { continue };
                if !book::calc::is_py_formula(f) {
                    continue;
                }
                // **変わっていないセルは投げない**(発注者 2026-08-14
                // 「UDF の呼び出しは重い」)。100 行あるとき、1つ直すたびに
                // 100 回ぶんを投げ直していた。手回し(@計算)のときは全部
                let changed = book::calc::py_cell_stamp(sh, *p)
                    != self.udf_stamp.get(&(i, *p)).copied();
                if !auto || changed {
                    if let Some((name, args)) = book::calc::eval_py_call(sh, f) {
                        calls.push((p.a1(), name, args));
                        cells.push(*p);
                    }
                }
            }
            if !calls.is_empty() {
                per_sheet.push((i, calls));
                sent.push((i, cells));
            }
        }
        if std::env::var_os("JO_UDF_LOG").is_some() {
            for (i, cs) in &per_sheet {
                eprintln!(
                    "[udf] シート{i}: {} 件 → {:?}",
                    cs.len(),
                    cs.iter().map(|(c, n, a)| (c.as_str(), n.as_str(), a.len())).collect::<Vec<_>>()
                );
            }
        }
        if per_sheet.is_empty() {
            if !auto {
                self.status = ui::t!("no_cell_calls_function").into();
            }
            return;
        }
        // Tie the called names to officework.funcs entries. When one is missing,
        // say which
        let names: Vec<String> = {
            let mut v: Vec<String> = per_sheet
                .iter()
                .flat_map(|(_, cs)| cs.iter().map(|(_, n, _)| n.clone()))
                .collect();
            v.sort();
            v.dedup();
            v
        };
        let mut resolved: std::collections::HashMap<String, (String, String)> = Default::default();
        let mut missing: Vec<String> = Vec::new();
        for n in &names {
            match resolve_udf(n) {
                Ok(mf) => {
                    resolved.insert(n.clone(), mf);
                }
                Err(e) => missing.push(e),
            }
        }
        if !missing.is_empty() {
            self.status = match binder() {
                Some(b) => ui::tf!("put_py", missing.join(" / "), b.display()).into(),
                None => no_binder_message().into(),
            };
            return;
        }
        // Only the modules that are called are imported (the rest does not run)
        let mut mods: Vec<String> = Vec::new();
        for (m, _) in resolved.values() {
            if !mods.contains(m) {
                mods.push(m.clone());
            }
        }
        // (セル, モジュール, 関数, 引数)へ組み替える
        let per_sheet: Vec<FormulaCallsPerSheet> =
            per_sheet
                .into_iter()
                .map(|(i, calls)| {
                    let calls = calls
                        .into_iter()
                        .map(|(cell, name, args)| {
                            let (m, f) = resolved[name.as_str()].clone();
                            (cell, m, f, args)
                        })
                        .collect();
                    (i, calls)
                })
                .collect();
        let dir = cage_work_dir("jo-udf");
        let _ = std::fs::create_dir_all(&dir);
        let binder_dir = binder();
        let data = data_dir();
        let mut scripts = Vec::new();
        for (i, calls) in &per_sheet {
            let out = dir.join(format!("out{i}.txt"));
            scripts.push((
                *i,
                dir.join(format!("udf{i}.py")),
                out.clone(),
                build_udf_script(binder_dir.as_deref(), &mods, calls, &out),
            ));
        }
        if !auto {
            self.status = ui::t!("calculating_function").into();
        }
        self.udf_busy = true;
        let task = cx.background_executor().spawn(async move {
            let _clean = CleanOnDrop(dir.clone());
            let py = find_python();
            let mut results = Vec::new();
            for (i, py_path, out_path, script) in scripts {
                std::fs::write(&py_path, script).map_err(|e| e.to_string())?;
                // 関数もサンドボックスの中で走らせる。呼び出しはシートごとに
                // 1回にまとめてあるので、サンドボックスの起動(数十ミリ秒)は1セルごとには
                // 掛からない。funcs の置き場は読み取り専用で見せる。
                // 時間制限つき(30秒)。関数は値の計算だけ — それより長いのは異常
                // The binder is shown read-only: a cell function only computes
                let mut c = udf_command(&py, &dir, data.as_deref());
                let (ok, _, err) = run_with_timeout(c.arg(&py_path), 30)?;
                if !ok {
                    let last = err
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("原因不明");
                    return Err(format!("PY の計算に失敗: {last}"));
                }
                let raw = std::fs::read_to_string(&out_path).unwrap_or_default();
                results.push((i, raw));
            }
            Ok(results)
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                this.udf_busy = false;
                match r {
                    Ok(outs) => {
                        // 自動の計算は undo の節目を作らない(利用者の1手ではない)
                        if !auto {
                            this.checkpoint_book();
                        }
                        let (mut total, mut conflicts) = (0usize, 0usize);
                        for (i, raw) in outs {
                            let results = parse_udf_output(&raw);
                            let prev: std::collections::HashMap<Pos, (u32, u32)> = this
                                .py_spills
                                .iter()
                                .filter(|((si, _), _)| *si == i)
                                .map(|((_, p), d)| (*p, *d))
                                .collect();
                            let (spills, n, c) =
                                apply_py_results(&mut this.book.sheets[i], &results, &prev, this.book.date1904);
                            this.py_spills.retain(|(si, _), _| *si != i);
                            for (p, d) in spills {
                                this.py_spills.insert((i, p), d);
                            }
                            recalc_book(&mut this.book, i);
                            total += n;
                            conflicts += c;
                        }
                        // **投げたセルの指紋だけ**を控える(同じ引数で回り
                        // 続けないため)。**全部を控え直してはいけない** —
                        // 走っている間に増えたセルまで「計算済み」になり、
                        // 二度と走らない(2026-08-14。表の3行目が #PY? の
                        // まま残った本当の原因)。投げていない物は指紋を
                        // 持たないまま残り、次の見回りで拾われる
                        for (i, cells) in &sent {
                            let sh = &this.book.sheets[*i];
                            for p in cells {
                                match book::calc::py_cell_stamp(sh, *p) {
                                    Some(st) => {
                                        this.udf_stamp.insert((*i, *p), st);
                                    }
                                    // 式でなくなった(消された)— 控えも消す
                                    None => {
                                        this.udf_stamp.remove(&(*i, *p));
                                    }
                                }
                            }
                        }
                        this.sync_input();
                        if conflicts > 0 {
                            this.status = ui::tf!(
                                "functions_computed_cells_gave",
                                total,
                                conflicts
                            )
                            .into();
                        } else if !auto {
                            this.dirty = true;
                            this.status =
                                ui::tf!("functions_computed_cells_ctrl", total).into();
                        }
                    }
                    Err(e) => this.status = e.into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// plugins の手続きを走らせる。**動いている calc をそのまま操る** —
    /// 一時ファイルの複製ではなく、子のプロセスが aiseed-office のソケット越しに
    /// このブックを書く(記事の「ファイルではなく Excel そのものを操作する」)。
    /// 何回書いても Ctrl+Z 一回で戻る(頭で節目を1つ置き、その間 rpc は置かない)。
    /// **サンドボックスの中で走らせる**(手引き macro-manual「サンドボックス」)。
    /// 開いているブックへの書き込みはソケット越しなので、ソケットの置き場だけ
    /// サンドボックスの中に見せる。bwrap が無い機械では今までどおり普通に走らせる。
    pub(crate) fn run_macro_named(&mut self, group: Option<&str>, name: &str, cx: &mut Context<Self>) {
        let found = pyrun::entry::discover_here();
        let hit = match group {
            Some(g) => found.get(g, name),
            None => found
                .get(pyrun::entry::PLUGINS, name)
                .or_else(|| found.get(pyrun::entry::RIBBON, name)),
        }
        .cloned();
        match hit {
            Some(e) => self.run_entry(&e.module, &e.attr, name, None, cx),
            None => {
                self.status = match binder() {
                    Some(b) => ui::tf!("there_no_py_files", name, b.display().to_string()).into(),
                    None => no_binder_message().into(),
                }
            }
        }
    }

    /// Runs one entry (`module:attr`) of the binder. The binder goes on
    /// `sys.path`, so `macros.x` imports without pip. What a macro receives is
    /// the same as before: nothing (it drives the open book through the socket).
    /// `name` is what the status line shows.
    ///
    /// `report` is `Some(debug)` when the macros dialog asked for the run: what
    /// the macro printed and the error go to the pane of the dialog (always for
    /// a debug run, only on an error for a plain run).
    pub(crate) fn run_entry(
        &mut self,
        module: &str,
        attr: &str,
        name: &str,
        report: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if !self.commit() {
            if let Some(d) = self.macro_dlg.as_mut() {
                d.running = false;
            }
            return;
        }
        let binder_dir = binder();
        let data = data_dir();
        let script = pyrun::entry::run_script(binder_dir.as_deref(), module, attr);
        let dir = cage_work_dir("jo-plugin");
        let _ = std::fs::create_dir_all(&dir);
        let name = name.to_string();
        self.checkpoint_book();
        self.rpc_batch = true;
        let caged = pyrun::cage_works();
        self.status = if caged {
            ui::tf!("running_macro_python_sandbox", name.clone()).into()
        } else {
            ui::tf!("running", name.clone()).into()
        };
        // The socket of this run: it reaches this book only. When it cannot be
        // opened the macro still runs, and its calls fail with "cannot connect"
        let sock = ops::MacroSock::open(ops::Scope { tab: self.tab_id, folder: data.clone() }).ok();
        let task = cx.background_executor().spawn(async move {
            let _clean = CleanOnDrop(dir.clone());
            // The socket lives until the process has ended
            let _sock = sock;
            let mut c = entry_command(&dir, &script, data.as_deref(), _sock.as_ref())?;
            // 時間制限つき(60秒)。返りは (終わったか, 出力, 誤り)
            run_with_timeout(&mut c, 60)
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                this.rpc_batch = false;
                this.sync_input();
                // What the dialog shows: the output, and the whole error text
                if let (Some(debug), Some(d)) = (report, this.macro_dlg.as_mut()) {
                    match &r {
                        Ok((ok, out, err)) => d.set_result(*ok, out, err, debug),
                        Err(e) => d.set_result(false, "", e, debug),
                    }
                }
                this.status = match r {
                    Ok((true, out, _)) => {
                        let out = out.trim().to_string();
                        if out.is_empty() {
                            ui::tf!("ran_ctrl_z_undoes", name).into()
                        } else {
                            format!(
                                "{name}: {}(出力{}行。Ctrl+Z で1手で戻せます)",
                                out.lines().last().unwrap_or_default(),
                                out.lines().count()
                            )
                            .into()
                        }
                    }
                    Ok((false, _, err)) => {
                        let last = err
                            .lines()
                            .rev()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or("原因不明")
                            .to_string();
                        format!("{name}: {last}").into()
                    }
                    Err(e) => format!("{name}: {e}").into(),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// 古いブックに載っていたコードを .py に取り出す。**実行はしない** —
    /// 中身を確かめてから plugins へ置くのは人の手(それが取り込みの門)
    pub(crate) fn export_python_dialog(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(code) = self
            .book
            .scripts
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, c)| c.clone())
        else {
            self.status = ui::tf!("not_exist_list_lists", name).into();
            return;
        };
        let fname = format!("{name}.py");
        let ask = cx.background_executor().spawn(async move {
            rfd::FileDialog::new()
                .add_filter("python", &["py"])
                .set_file_name(&fname)
                .save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    this.status = match std::fs::write(&p, &code) {
                        Ok(_) => ui::tf!(
                            "took_out_check_contents",
                            p.display().to_string()
                        )
                        .into(),
                        Err(e) => ui::tf!("cant_write", e.to_string()).into(),
                    };
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// .py ファイルを選んで回す(コードは利用者のファイルにある —
    /// CSV/TSV を選んで、ウィザードのパネル(文字コード・区切り・置き場所・
    /// プレビュー)を開く。読み直しは Python(CP932 も読める)。
    pub(crate) fn import_text_dialog(&mut self, cx: &mut Context<Self>) {
        let ask = cx
            .background_executor()
            .spawn(async {
                rfd::FileDialog::new()
                    .add_filter("テキストのデータ・PDF", &["csv", "tsv", "txt", "pdf"])
                    .pick_file()
            });
        cx.spawn(async move |this, cx| {
            let Some(p) = ask.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.import_pend = Some(ImportPend {
                    path: p,
                    enc: 0,
                    delim: 0,
                    custom: String::new(),
                    dest: this.cursor,
                    grid: Vec::new(),
                    used: (String::new(), String::new()),
                    pdf: Vec::new(),
                    pdf_at: 0,
                });
                this.import_reparse(cx);
            });
        })
        .detach();
    }

    /// いまの設定(文字コード・区切り)でファイルを読み直し、パネルを出し直す。
    pub(crate) fn import_reparse(&mut self, cx: &mut Context<Self>) {
        let Some(pend) = &self.import_pend else { return };
        // PDF は別の道。文字コードも区切りも関わりません
        if pend.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
            self.pdf_reparse(cx);
            return;
        }
        let (path, enc, delim) = (
            pend.path.clone(),
            import_encs()[pend.enc].2.to_string(),
            match import_delims()[pend.delim].2 {
                "その他" => {
                    if pend.custom.is_empty() { ",".into() } else { pend.custom.clone() }
                }
                d => d.to_string(),
            },
        );
        let job = cx.background_executor().spawn(async move {
            let dir = workdir("csv");
            let _ = std::fs::create_dir_all(&dir);
            let _clean = CleanOnDrop(dir.clone());
            // csv.py という名前は標準ライブラリの csv を隠してしまう(踏んだ)
            let py_path = dir.join("jo_csv.py");
            if std::fs::write(&py_path, CSV_PY).is_err() {
                return Err(ui::t!("cant_write_temporary_file").to_string());
            }
            let o = std::process::Command::new(find_python())
                .arg(&py_path)
                .arg(&path)
                .arg(&enc)
                .arg(&delim)
                .output();
            match o {
                Ok(o) if o.status.success() => {
                    Ok(String::from_utf8_lossy(&o.stdout).to_string())
                }
                Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
                Err(e) => Err(format!("Python が起動できません: {e}")),
            }
        });
        cx.spawn(async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(data) => {
                        let mut rows = data.split('\u{1e}');
                        // 1行目は下ごしらえの報告(\x01 文字コード \x1f 区切り)
                        let meta = rows.next().unwrap_or_default();
                        let used = meta
                            .strip_prefix('\u{01}')
                            .and_then(|m| m.split_once('\u{1f}'))
                            .map(|(e, d)| (e.to_string(), d.to_string()))
                            .unwrap_or_default();
                        let grid: Vec<Vec<String>> = rows
                            .map(|row| row.split('\u{1f}').map(|f| f.to_string()).collect())
                            .collect();
                        if let Some(pend) = &mut this.import_pend {
                            pend.grid = grid;
                            pend.used = used;
                        }
                        this.import_pick();
                    }
                    Err(e) => {
                        this.status = ui::tf!("not_read", e).into();
                        this.import_pick(); // パネルは残す(設定を替えて再挑戦できる)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 取り込みウィザードのパネルを(いまの下ごしらえから)組む。
    /// 予測の答えを新しいシートに置く。
    ///
    /// 形は Excel と同じで、**実績の行と予測の行を分けます**。境目の1点だけは
    /// 両方に入れます — 分けたままだと折れ線が切れて見えるためです。
    fn forecast_place(
        &mut self,
        raw: &str,
        labels: Vec<String>,
        values: Vec<f64>,
        heading: String,
        cx: &mut Context<Self>,
    ) {
        let numbers = |k: &str| -> Vec<f64> {
            raw.split_once(&format!("\"{k}\":["))
                .and_then(|(_, r)| r.split_once(']'))
                .map(|(body, _)| body.split(',').filter_map(|x| x.trim().parse().ok()).collect())
                .unwrap_or_default()
        };
        let one_of = |k: &str| -> f64 {
            raw.split_once(&format!("\"{k}\":"))
                .and_then(|(_, r)| {
                    let t: String =
                        r.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == 'e').collect();
                    t.parse().ok()
                })
                .unwrap_or(0.0)
        };
        let (fc, lo, up) = (numbers("forecast"), numbers("lower"), numbers("upper"));
        if fc.is_empty() {
            self.status = ui::t!("forecast_result_cannot_read").into();
            return;
        }
        let season = one_of("season") as u32;
        let sigma = one_of("sigma");
        self.checkpoint();
        let name = crate::util::unique_sheet_name_for(&self.book, ui::t!("forecast"));
        let mut sh = self.book.fresh_sheet(&name);
        let actual = if heading.is_empty() { ui::t!("actual").to_string() } else { heading };
        for (c, t) in [
            (0u32, ui::t!("period").to_string()),
            (1, actual),
            (2, ui::t!("forecast").to_string()),
            (3, ui::t!("lower").to_string()),
            (4, ui::t!("upper").to_string()),
        ] {
            sh.set(Pos::new(0, c), book::Cell::input(&t));
        }
        let n = values.len();
        for (i, v) in values.iter().enumerate() {
            sh.set(Pos::new(i as u32 + 1, 0), book::Cell::input(&labels[i]));
            sh.set(Pos::new(i as u32 + 1, 1), book::Cell::input(&v.to_string()));
        }
        // 境目。**最後の実績を予測の列にも置く**(線を繋ぐため)
        sh.set(Pos::new(n as u32, 2), book::Cell::input(&values[n - 1].to_string()));
        for (j, v) in fc.iter().enumerate() {
            let r = (n + j + 1) as u32;
            sh.set(Pos::new(r, 0), book::Cell::input(&ui::tf!("forecast_2", j + 1)));
            sh.set(Pos::new(r, 2), book::Cell::input(&format!("{v:.2}")));
            sh.set(Pos::new(r, 3), book::Cell::input(&format!("{:.2}", lo[j])));
            sh.set(Pos::new(r, 4), book::Cell::input(&format!("{:.2}", up[j])));
        }
        // **The note is left on the sheet.** The status bar is overwritten right after by the
        // message about the chart, so writing it only there would leave no one knowing what
        // the interval means.
        let season = if season > 1 {
            ui::tf!("season_periods_found_automatically", season).to_string()
        } else {
            ui::t!("no_season_found").to_string()
        };
        let note_div = ui::tf!(
            "forecast_periods_ahead_interval",
            fc.len(),
            season.clone(),
            sigma
        )
        .to_string();
        sh.set(Pos::new((n + fc.len() + 2) as u32, 0), book::Cell::input(&note_div));
        self.book.sheets.push(sh);
        let si = self.book.sheets.len() - 1;
        self.switch_sheet(si);
        self.dirty = true;
        self.anchor = Some(Pos::new((n + fc.len()) as u32, 4));
        self.cursor = Pos::new(0, 0);
        self.insert_chart_kind(Pos::new(0, 0), Pos::new((n + fc.len()) as u32, 4), "line", cx);
        self.anchor = None;
        self.status = note_div.into();
    }

    /// **ピボットに連動する図を描き直す**(ピボットグラフ。2026-08-22)。
    ///
    /// 指図に置き場(`chart_at`)が入っているときだけ働きます。ピボットを
    /// 置き直すたびに呼ばれるので、**図がピボットに遅れません** — 遅れると、
    /// 同じ画面に食い違う2つの数字が並びます。
    pub(crate) fn pivot_chart_redraw(&mut self, pi: usize, cx: &mut Context<Self>) {
        let Some(d) = self.book.pivots.get(pi).cloned() else { return };
        let Some(at) = d.chart_at else { return };
        let Some(si) = self.book.sheets.iter().position(|s| s.name == d.sheet) else { return };
        if self.active != si {
            return; // 別のシートを見ている間は描かない(絵は開いたときに追いつく)
        }
        // 古い図を外す。**同じ場所に重ねない**
        self.book.sheets[si].images_new.retain(|im| im.at != at);
        // **総計は図に入れません。**入れると、総計の棒だけが飛び抜けて、
        // 他の棒が潰れて読めなくなります(実機で見た)
        let grand_row = u32::from(d.totals);
        let grand_col = u32::from(d.totals && !d.cols_sel.is_empty());
        let line = d.size.0.saturating_sub(grand_row);
        let row_box = d.size.1.saturating_sub(grand_col);
        if line < 2 || row_box < 2 {
            return;
        }
        let a = d.dest;
        let b = Pos::new(d.dest.row + line - 1, d.dest.col + row_box - 1);
        self.chart_dest = Some(at);
        self.insert_chart_kind(a, b, "bar", cx);
    }

    /// **Forecast sheet** (2026-08-22, the [large] item on the task list).
    ///
    /// The **rightmost numeric column** of the selected range is taken as the actuals, and the
    /// column to its left as the labels. It forecasts ahead with exponential smoothing, lays
    /// out actuals, forecast, lower bound and upper bound on a new sheet, and adds a line
    /// chart.
    ///
    /// **The interval is an estimate, not a promise.** The status bar says so.
    pub(crate) fn forecast_run(&mut self, h: usize, cx: &mut Context<Self>) {
        // These read formulas and write cells, which a large table does not have
        if self.is_large() {
            self.large_refuse();
            return;
        }
        let (a, b) = if self.anchor.is_some() {
            self.sel_rect()
        } else {
            let (rows, cols) = self.sheet().extent();
            if rows < 5 || cols == 0 {
                self.status =
                    ui::t!("forecasting_needs_least_4").into();
                return;
            }
            (Pos::new(0, 0), Pos::new(rows - 1, cols - 1))
        };
        // 数の列を右から探す。ラベルはその左の列(無ければ番号)
        let sh = self.sheet();
        let num_cols = (a.col..=b.col).rev().find(|&c| {
            (a.row + 1..=b.row)
                .filter(|&r| matches!(sh.get(Pos::new(r, c)).map(|x| &x.value), Some(book::Value::Number(_))))
                .count()
                >= 4
        });
        let Some(vc) = num_cols else {
            self.status = ui::t!("no_column_numbers_found").into();
            return;
        };
        let lc = (vc > a.col).then(|| vc - 1);
        let mut labels: Vec<String> = Vec::new();
        let mut values: Vec<f64> = Vec::new();
        for r in a.row + 1..=b.row {
            let Some(book::Value::Number(v)) = sh.get(Pos::new(r, vc)).map(|x| x.value.clone())
            else {
                continue;
            };
            labels.push(match lc {
                Some(c) => sh.get(Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default(),
                None => (values.len() + 1).to_string(),
            });
            values.push(v);
        }
        if values.len() < 4 {
            self.status = ui::t!("forecasting_needs_least_4_numbers").into();
            return;
        }
        let heading = sh.get(Pos::new(a.row, vc)).map(|x| x.value.display()).unwrap_or_default();
        let json = format!(
            "{{\"values\":[{}],\"horizon\":{},\"conf\":0.95,\"season\":0}}",
            values.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            h
        );
        self.status = ui::t!("forecasting").into();
        let task = cx.background_executor().spawn(async move {
            let dir = workdir("forecast");
            let _ = std::fs::create_dir_all(&dir);
            let _clean = CleanOnDrop(dir.clone());
            let jp = dir.join("spec.json");
            let pp = dir.join("jo_forecast.py");
            std::fs::write(&jp, json).map_err(|e| e.to_string())?;
            std::fs::write(&pp, pyrun::FORECAST_PY).map_err(|e| e.to_string())?;
            let o = std::process::Command::new(find_python())
                .arg(&pp)
                .arg(&jp)
                .output()
                .map_err(|e| ui::tf!("cant_start_python", e).to_string())?;
            if !o.status.success() {
                let err = String::from_utf8_lossy(&o.stderr);
                let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("原因不明");
                return Err(if err.contains("No module named") {
                    ui::tf!("tools_forecast_needs_missing",
                            pyrun::pip_hint("numpy scipy")).to_string()
                } else {
                    ui::tf!("cannot_forecast", last).to_string()
                });
            }
            Ok(String::from_utf8_lossy(&o.stdout).to_string())
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(raw) => this.forecast_place(&raw, labels, values, heading, cx),
                    Err(e) => this.status = e.into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **PDF から表を取り出す**(2026-08-21 の D群)。
    ///
    /// PDF に「表」という構造はありません。字と、その座標と、線だけです。
    /// 罫線があればそれで切り、無ければ文字の位置から推し量ります。
    /// **どちらで取ったかは画面に出します** — 推し量って取った表を、
    /// 正確に取れた表と同じ顔で出すと、ずれたまま気づけません。
    pub(crate) fn pdf_reparse(&mut self, cx: &mut Context<Self>) {
        let Some(pend) = &self.import_pend else { return };
        let path = pend.path.clone();
        self.status = ui::t!("looking_tables_pdf").into();
        let job = cx.background_executor().spawn(async move {
            let dir = workdir("pdf");
            let _ = std::fs::create_dir_all(&dir);
            let _clean = CleanOnDrop(dir.clone());
            let py_path = dir.join("jo_pdf.py");
            if std::fs::write(&py_path, pyrun::PDF_TABLE_PY).is_err() {
                return Err(ui::t!("cant_write_temporary_file").to_string());
            }
            let o = std::process::Command::new(find_python())
                .arg(&py_path)
                .arg(&path)
                .output();
            match o {
                Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).to_string()),
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr);
                    let last =
                        err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("原因不明");
                    Err(if err.contains("No module named") {
                        ui::tf!(
                            "tool_reads_pdfs_pdfplumber",
                            pyrun::pip_hint("pdfplumber")
                        )
                        .to_string()
                    } else {
                        ui::tf!("cannot_read_pdf", last).to_string()
                    })
                }
                Err(e) => Err(ui::tf!("cant_start_python", e).to_string()),
            }
        });
        cx.spawn(async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(raw) => {
                        let tables = parse_pdf_tables(&raw);
                        if tables.is_empty() {
                            this.import_pend = None;
                            this.status = ui::t!(
                                "no_table_found_pdf"
                            )
                            .into();
                        } else if let Some(p) = &mut this.import_pend {
                            p.pdf_at = 0;
                            p.grid = tables[0].2.clone();
                            p.pdf = tables;
                            this.import_pick();
                        }
                    }
                    Err(e) => {
                        this.import_pend = None;
                        this.status = e.into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn import_pick(&mut self) {
        let Some(pend) = &self.import_pend else { return };
        let mut items: Vec<String> = Vec::new();
        let (encs, delims) = (import_encs(), import_delims());
        let enc_label = if pend.enc == 0 && !pend.used.0.is_empty() {
            format!("{}({})", encs[0].1, pend.used.0)
        } else {
            encs[pend.enc].1.to_string()
        };
        // 区切りの名も画面の字 — 訳す。読めない字はそのまま括って見せる
        let delim_name = |d: &str| match d {
            "," => ui::t!("comma").to_string(),
            "\t" => ui::t!("tab").to_string(),
            ";" => ui::t!("semicolon").to_string(),
            ":" => ui::t!("colon").to_string(),
            " " => ui::t!("space").to_string(),
            other => format!("「{other}」"),
        };
        let delim_label = if pend.delim == 0 && !pend.used.1.is_empty() {
            format!("{}({})", delims[0].1, delim_name(&pend.used.1))
        } else if delims[pend.delim].2 == "other_2" && !pend.custom.is_empty() {
            format!("{}{}", delims[pend.delim].1, delim_name(&pend.custom))
        } else {
            delims[pend.delim].1.to_string()
        };
        if pend.pdf.is_empty() {
            items.push(format!("{}: {}", ui::t!("encoding"), enc_label));
            items.push(format!("{}: {}", ui::t!("delimiter"), delim_label));
        } else {
            // PDF は文字コードも区切りも関わりません。代わりに
            // **どの表か**と、**どうやって取ったか**を出します
            let (page, how, _) = &pend.pdf[pend.pdf_at.min(pend.pdf.len() - 1)];
            items.push(format!(
                "{}: {}",
                ui::t!("table_2"),
                ui::tf!("page_3", pend.pdf_at + 1, pend.pdf.len(), page)
            ));
            // **台本は鍵だけを返します。**画面の字はここで訳します —
            // 台本が日本語を返すと、13言語で日本語が出ます
            let how_label = if how == "lines" {
                ui::t!("ruling_lines")
            } else {
                ui::t!("text_positions_guess")
            };
            items.push(format!("{}: {}", ui::t!("how_found"), how_label));
            if how == "text" {
                items.push(ui::t!("note_there_no_ruling")
                    .to_string());
            }
        }
        items.push(format!("{}: {}", ui::t!("destination"), pend.dest.a1()));
        // プレビュー(先頭3行。長ければ詰める)
        for (i, row) in pend.grid.iter().take(3).enumerate() {
            let mut line = row.join(" | ");
            if line.chars().count() > 42 {
                line = line.chars().take(42).collect::<String>() + "…";
            }
            items.push(format!("{} {}: {}", "·", i + 1, line));
        }
        items.push(format!(
            "→ {}",
            ui::tf!("import_rows", pend.grid.len())
        ));
        let at = self.pop_anchor();
        let name = pend
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.pick_note =
            Some(ui::tf!("text_import_click_line", name).into());
        self.pick_kind = "csv-import-pick";
        // この一覧は**訳した字がそのまま鍵**(受け口も ui::t! で頭を作って
        // 突き合わせる)。だから鍵と見出しは同じでよい
        self.pick = Some((plain(items), at));
    }

    /// **Typesets an equation and floats it on the sheet as an image.** The typesetting is
    /// done by the engine (typeset::math, typst + mitex), not by Python (2026-09-02).
    /// If it cannot be typeset, the reason is shown in the status bar.
    pub(crate) fn insert_equation(&mut self, tex: String, cx: &mut Context<Self>) {
        let at = self.cursor;
        self.status = ui::t!("typesetting").into();
        let task = cx.background_executor().spawn(async move {
            let font = typeset::font::for_document(None)
                .ok()
                .and_then(|(f, _)| typeset::font::load(f).ok());
            typeset::math::set_formula(&tex, 11.0, font.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(k) => {
                        this.checkpoint();
                        // 画面の画素は 1 インチ 100 画素で置く(the same as every placed picture)
                        let px = |mm: f32| mm / 25.4 * 100.0;
                        this.sheet_mut().images_new.push(book::SheetImage {
                            file: String::new(),
                            look: Default::default(),
                            at,
                            dx_px: 0.0,
                            dy_px: 0.0,
                            width_px: px(k.w_mm),
                            height_px: px(k.h_mm),
                            data: k.png,
                            z: 0,
                        });
                        this.dirty = true;
                        this.status = ui::tf!("placed_image_goes_into_xlsx", ui::t!("equation"), at.a1()).into();
                    }
                    Err(e) => this.status = ui::tf!("cannot_typeset_equation", e).into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// ゴールシーク。変えるセルの値を割線法で探す(表の複製の上で試す)。
    pub(crate) fn goal_seek(&mut self, target: Pos, goal: f64, var: Pos) {
        // These read formulas and write cells, which a large table does not have
        if self.is_large() {
            self.large_refuse();
            return;
        }
        let base = self.sheet().clone();
        if base.get(target).and_then(|c| c.formula.as_ref()).is_none() {
            self.status = ui::tf!("not_formula_cell", target.a1()).into();
            return;
        }
        let found = solve_goal(&base, target, goal, var);
        match found {
            Some(x) => {
                let x = (x * 1e9).round() / 1e9;
                self.checkpoint();
                let fmt = self.sheet().get(var).map(|c| c.fmt.clone()).unwrap_or_default();
                let mut cell = Cell::input(&format!("{x}"));
                cell.fmt = fmt;
                self.sheet_mut().set(var, cell);
                recalc_book(&mut self.book, self.active);
                self.dirty = true;
                self.sync_input();
                self.status = ui::tf!(
                    "becomes_ctrl_z_undoes",
                    var.a1(),
                    x,
                    target.a1(),
                    goal
                )
                .into();
            }
            None => {
                self.status = ui::tf!(
                    "no_solution_found_may",
                    var.a1(),
                    target.a1()
                )
                .into();
            }
        }
    }
}

impl Calc {
    /// データテーブル(感度表)。選んだ矩形の縁に置いた入力値を差し替えながら
    /// 式を計算し、中身を**値として**埋める。Excel の作法に合わせる:
    /// - 1変数(列): 左の列に入力値、上の行に式、角は空
    /// - 2変数: **角が式**、左の列と上の行に入力値
    ///
    /// 本家は TABLE() の配列式で後から追随するが、うちは**その時の値**
    /// (ピボットと同じ割り切り)。入力を直したらもう一度押す。
    /// 計算はブックの複製の上でやるので、途中の値が本物に混ざらない
    pub(crate) fn data_table(&mut self, col_in: Option<Pos>, row_in: Option<Pos>) {
        // These read formulas and write cells, which a large table does not have
        if self.is_large() {
            self.large_refuse();
            return;
        }
        let (a, b) = self.sel_rect();
        if a.row >= b.row || a.col >= b.col {
            self.status =
                ui::t!("select_rectangular_range_holding").into();
            return;
        }
        let si = self.active;
        let two = row_in.is_some() && col_in.is_some();
        // 埋める先と、そのとき差し替える入力の組
        let mut jobs: Vec<MergeJob> = Vec::new();
        if two {
            let (ci, ri) = (col_in.unwrap(), row_in.unwrap());
            // 角(a)が式。左の列 = 列の入力、上の行 = 行の入力
            if self.sheet().get(a).and_then(|c| c.formula.as_ref()).is_none() {
                self.status =
                    ui::tf!("two_variables_corner_formula", a.a1()).into();
                return;
            }
            for r in (a.row + 1)..=b.row {
                for c in (a.col + 1)..=b.col {
                    let cv = self.sheet().get(Pos::new(r, a.col)).map(|x| x.editable()).unwrap_or_default();
                    let rv = self.sheet().get(Pos::new(a.row, c)).map(|x| x.editable()).unwrap_or_default();
                    if cv.is_empty() || rv.is_empty() {
                        continue;
                    }
                    jobs.push((Pos::new(r, c), vec![(ci, cv), (ri, rv)], a));
                }
            }
        } else {
            let Some(ci) = col_in.or(row_in) else {
                self.status = ui::t!("type_input_cell_b2").into();
                return;
            };
            // 1変数(列): 上の行の式ごとに、左の列の値を差し替える
            for r in (a.row + 1)..=b.row {
                let cv = self.sheet().get(Pos::new(r, a.col)).map(|x| x.editable()).unwrap_or_default();
                if cv.is_empty() {
                    continue;
                }
                for c in (a.col + 1)..=b.col {
                    let f = Pos::new(a.row, c);
                    if self.sheet().get(f).and_then(|x| x.formula.as_ref()).is_none() {
                        continue;
                    }
                    jobs.push((Pos::new(r, c), vec![(ci, cv.clone())], f));
                }
            }
        }
        if jobs.is_empty() {
            self.status = ui::t!(
                "nothing_fill_formula_goes"
            )
            .into();
            return;
        }
        // 複製の上で回す(本物は最後に1手で書き換える)
        let mut work = self.book.clone();
        let mut out: Vec<(Pos, book::Value)> = Vec::new();
        for (dest, inputs, f) in &jobs {
            for (p, v) in inputs {
                let fmt = work.sheets[si].get(*p).map(|c| c.fmt.clone()).unwrap_or_default();
                let mut cell = book::Cell::input(v);
                cell.fmt = fmt;
                work.sheets[si].set(*p, cell);
            }
            recalc_book(&mut work, si);
            out.push((*dest, work.sheets[si].value(*f)));
        }
        self.checkpoint();
        for (p, v) in &out {
            let fmt = self.sheet().get(*p).map(|c| c.fmt.clone()).unwrap_or_default();
            let mut cell = book::Cell::input(&v.display());
            cell.fmt = fmt;
            self.sheet_mut().set(*p, cell);
        }
        recalc_book(&mut self.book, si);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!(
            "data_table_filled_answers",
            out.len(),
            if two { ui::t!("two_variables") } else { ui::t!("one_variable") }
        )
        .into();
    }
}

/// PDF の台本の返しを (ページ, 取り方, セル) の並びにする。
///
/// 形は台本と揃えた区切り文字づけです。**読めない物が来たら空を返します** —
/// 半端に読めた表を出すと、そこから数字がずれます。
pub(crate) fn parse_pdf_tables(raw: &str) -> Vec<(u32, String, Vec<Vec<String>>)> {
    let raw = raw.trim_end_matches(['\n', '\r']);
    if raw.is_empty() {
        return Vec::new();
    }
    raw.split('\u{1d}')
        .filter_map(|t| {
            let (head, body) = t.split_once('\u{1e}')?;
            let (page, how) = head.split_once('\u{1f}')?;
            let page: u32 = page.trim().parse().ok()?;
            let rows: Vec<Vec<String>> = body
                .split('\u{1e}')
                .map(|r| r.split('\u{1f}').map(|c| c.to_string()).collect())
                .collect();
            (!rows.is_empty()).then_some((page, how.to_string(), rows))
        })
        .collect()
}

/// 選んだ範囲の形(推奨グラフの判断に使う)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RangeShape {
    /// 項目(行)の数。見出し行は数えない
    pub(crate) points: usize,
    /// 系列(2列目以降)の数
    pub(crate) series: usize,
    /// 1列目が全部数(項目名でなく X の値)
    pub(crate) first_col_numeric: bool,
    /// 1列目が日付・年・月に見える
    pub(crate) first_col_time: bool,
    /// 値に負の数がある(円グラフには向かない)
    pub(crate) has_negative: bool,
}

/// 「2024」「4月」「Q1」「2024/04」のような、時の流れに見える項目名か
pub(crate) fn looks_like_time_label(t: &str) -> bool {
    let t = t.trim();
    if t.is_empty() {
        return false;
    }
    if t.ends_with('月') || t.ends_with('年') || t.ends_with("年度") {
        return true;
    }
    if t.len() == 4 && t.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let up = t.to_ascii_uppercase();
    if up.len() == 2 && up.starts_with('Q') && up[1..].chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    // 2024/04・2024-04-01 のような区切りつきの数
    let parts: Vec<&str> = t.split(['/', '-', '.']).collect();
    parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

/// 範囲の形から、合う種類を合う順に並べる。
///
/// 決めは手引きの表のとおりです:
/// * 1列目が全部数なら散布図を先頭に
/// * 時系列か 13 行以上なら折れ線・面・縦棒
/// * 1系列で 2〜8 行、負の数が無ければ円・縦棒・横棒・折れ線
/// * それ以外は縦棒・横棒・折れ線・面
/// * 横棒は 20 行まで(それより多いと読めない)
pub(crate) fn recommended_kinds(sh: RangeShape) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    let mut push = |k: &'static str| {
        if !v.contains(&k) {
            v.push(k);
        }
    };
    let barh_ok = sh.points <= 20;
    let pie_ok = sh.series == 1 && (2..=8).contains(&sh.points) && !sh.has_negative;
    if sh.first_col_numeric && sh.series >= 1 {
        push("scatter");
    }
    if sh.first_col_time || sh.points > 12 {
        push("line");
        push("area");
        push("bar");
        if barh_ok {
            push("barh");
        }
    } else if pie_ok {
        push("pie");
        push("bar");
        push("barh");
        push("line");
        push("area");
    } else {
        push("bar");
        if barh_ok {
            push("barh");
        }
        push("line");
        push("area");
    }
    v
}

#[cfg(test)]
mod chart_tests {
    use super::*;

    fn shape(points: usize, series: usize) -> RangeShape {
        RangeShape { points, series, first_col_numeric: false, first_col_time: false, has_negative: false }
    }

    #[test]
    fn one_short_series_recommends_pie_first() {
        assert_eq!(recommended_kinds(shape(5, 1)), vec!["pie", "bar", "barh", "line", "area"]);
    }

    #[test]
    fn negative_values_never_recommend_pie() {
        let mut s = shape(5, 1);
        s.has_negative = true;
        assert!(!recommended_kinds(s).contains(&"pie"));
    }

    #[test]
    fn many_points_or_time_labels_recommend_line_first() {
        assert_eq!(recommended_kinds(shape(30, 2)), vec!["line", "area", "bar"]);
        let mut s = shape(6, 2);
        s.first_col_time = true;
        assert_eq!(recommended_kinds(s), vec!["line", "area", "bar", "barh"]);
    }

    #[test]
    fn numeric_first_column_puts_scatter_first() {
        let mut s = shape(6, 2);
        s.first_col_numeric = true;
        assert_eq!(recommended_kinds(s)[0], "scatter");
    }

    #[test]
    fn plain_table_recommends_column_first() {
        assert_eq!(recommended_kinds(shape(6, 3)), vec!["bar", "barh", "line", "area"]);
    }

    #[test]
    fn time_labels_are_recognised() {
        for t in ["2024", "4月", "2024年", "Q1", "2024/04", "2024-04-01"] {
            assert!(looks_like_time_label(t), "{t}");
        }
        for t in ["東京", "A", "12345", "", "りんご"] {
            assert!(!looks_like_time_label(t), "{t}");
        }
    }
}

#[cfg(test)]
mod plugins_seen_tests {
    use super::note_plugins;
    use std::path::PathBuf;
    use std::time::SystemTime;

    #[test]
    fn the_first_look_is_not_a_change() {
        let a = vec![(PathBuf::from("a.py"), 1u64, SystemTime::UNIX_EPOCH)];
        let mut b = a.clone();
        b[0].1 = 2;
        let mut last = None;
        // First look: recorded, reported as the first, not as a change
        assert_eq!(note_plugins(&mut last, a.clone()), (true, false));
        // The same again: nothing
        assert_eq!(note_plugins(&mut last, a), (false, false));
        // A different binder is a change, once
        assert_eq!(note_plugins(&mut last, b.clone()), (false, true));
        assert_eq!(note_plugins(&mut last, b), (false, false));
    }
}

/// The settings of the pivot table with the words of the language of the program
pub(crate) fn pivot_spec(def: &book::PivotDef) -> pivot::Spec {
    let mut spec = pivot::from_def(def);
    // **画面に出る札は Rust で訳してから渡します**(2026-08-26 の決め)。
    // The words are those of Euro-Office for a pivot table
    if def.subtotal_caption.is_empty() {
        spec.subtotal_label = ui::t!("pivot_subtotal").to_string();
    }
    if def.grand_caption.is_empty() {
        spec.grand_label = ui::t!("pivot_grand_total").to_string();
    }
    spec.agg_label = ui::tr_dyn(&def.agg).to_string();
    spec.names.blank = ui::t!("pivot_blank").to_string();
    spec.names.years = ui::t!("pivot_years").to_string();
    spec.names.quarter = ui::t!("pivot_quarter").to_string();
    spec.names.or = ui::t!("pivot_or").to_string();
    for (slot, month) in spec.names.months.iter_mut().zip(ui::t!("pivot_months").split(',')) {
        *slot = month.to_string();
    }
    spec
}

/// Where the headings of the fields of a pivot table are (column, row, field), for the filter
/// buttons. A month or quarter grouping shows its years first, under the same field
pub(crate) fn pivot_heads(d: &book::PivotDef) -> Vec<(u32, u32, String)> {
    // The fields of the two axes as they are laid out
    let (rows, cols): (Vec<String>, Vec<String>) = match &d.snap {
        Some(s) => {
            let name = |i: &u32| {
                let f = &s.fields[*i as usize];
                let base = f.group.as_ref().map(|g| g.base as usize).unwrap_or(*i as usize);
                s.fields[base].name.clone()
            };
            (s.rows.iter().map(name).collect(), s.cols.iter().map(name).collect())
        }
        None => (d.rows_sel.clone(), d.cols_sel.clone()),
    };
    // With column fields there is a line for the caption above the lines of those fields
    let head_row = cols.len() as u32;
    let mut out: Vec<(u32, u32, String)> =
        rows.iter().enumerate().map(|(i, f)| (i as u32, head_row, f.clone())).collect();
    out.extend(cols.iter().enumerate().map(|(i, f)| ((rows.len() + i) as u32, 0, f.clone())));
    out
}
