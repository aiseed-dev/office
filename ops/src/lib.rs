//! The vocabulary for operating a workbook, with the same meaning for every
//! caller (DESIGN, "One vocabulary for operations", step A; moved unchanged
//! from calc/src/rpc.rs on 2026-08-12).
//!
//! The one-line JSON commands are handled here: ping / book_info / new / open /
//! save / get / get_formula / set / expand, together with the backbone of the
//! connection added on 2026-08-12: calculate / selection / select /
//! activate_sheet / status / to_pdf / copy_sheet / delete_sheet / merges /
//! merge / unmerge / merge_area / clear / clear_contents / end. Everything that
//! belongs to a running app (asking about unsaved changes, undo checkpoints,
//! the status bar, notices on screen) lives behind [`Host`]. When calc
//! implements it, the API talks to a live sheet; when pysheet implements it,
//! the API talks to a file. A verb this API does not have is refused by
//! default, so the types say that we do not present something as possible when
//! it is not.
//!
//! App-specific commands (calc's ribbon / ui_state, used by the inspection
//! tools) stay in [`Host::extra`]. Opening the socket, the thread and the 30ms
//! polling stay in the app (calc/src/rpc.rs); only the meaning lives here.

use std::path::{Path, PathBuf};

/// 文書の中の表で、セル関数を使う(DESIGN「エンジンの統一」3段目)
/// 上書きの前の控え(バージョン履歴)。writer と calc で1本
mod damaged;
pub use damaged::{damaged_at, guards, note_read, note_recover_damaged, recover_damaged, Damaged};
pub mod history;
pub mod table;

/// PDF を作る(アプリが動いていなくても)。**どの機種でも使えます**
pub mod drawlist;
pub mod pdf;

/// 紙面を PNG にする。pdf と同じ紙面から、片方は紙、片方は絵になります
pub mod png;

/// Where the socket lives: `$XDG_RUNTIME_DIR/aiseed-office/<app>.sock`.
/// An AF_UNIX path may be at most 108 characters, so when it would be too long
/// we fall back to `/tmp/aiseed-office-UID/<app>.sock` (the Python side uses the
/// same rule). Unix only: the connection is designed as a unix socket on this
/// machine, and the Windows wheel, which ships only the engine, does not use
/// it. We noticed this when the 0.2.0 tag could no longer build the Windows
/// wheel here (2026-08-12; the publish check did its job and nothing reached
/// PyPI).
///
/// Keep the attribute directly above the function. On 2026-08-27 `pub mod pdf;`
/// was inserted between this comment and the function, so `#[cfg(unix)]`
/// applied to pdf instead. PDF disappeared on Windows and a socket was built in
/// its place, which crashed (found on 2026-08-28 in a Windows run).
#[cfg(unix)]
pub fn sock_path(app: &str) -> PathBuf {
    if let Some(base) = std::env::var_os("XDG_RUNTIME_DIR") {
        let p = PathBuf::from(&base).join("aiseed-office").join(format!("{app}.sock"));
        if p.as_os_str().len() <= 90 {
            return p;
        }
    }
    let uid = std::fs::metadata("/proc/self")
        .map(|m| std::os::unix::fs::MetadataExt::uid(&m))
        .unwrap_or(0);
    std::env::temp_dir().join(format!("aiseed-office-{uid}")).join(format!("{app}.sock"))
}

/// True when the socket is in the fallback folder `<temp>/aiseed-office-<uid>`
/// (the folder under `XDG_RUNTIME_DIR` is named just `aiseed-office`).
#[cfg(unix)]
fn is_fallback_sock(path: &std::path::Path) -> bool {
    path.parent()
        .and_then(|d| d.file_name())
        .is_some_and(|n| n.to_string_lossy().starts_with("aiseed-office-"))
}

/// Checks that the folder of a fallback socket is ours and private: a real
/// directory (not a link), owned by the effective uid, with no group or other
/// permission bits. Anything else (planted by another user) is not used.
///
/// A folder of ours that others could read but never write (0755, what the
/// versions before 2026-12-11 made) is narrowed to 0700 and used: nobody else
/// could have put a socket into it. One that others could write is refused.
#[cfg(unix)]
fn sock_dir_is_private(dir: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let m = std::fs::symlink_metadata(dir).map_err(|e| e.to_string())?;
    if !m.file_type().is_dir() {
        return Err("not a plain folder".into());
    }
    // SAFETY: geteuid has no preconditions and cannot fail
    if m.uid() != unsafe { libc::geteuid() } {
        return Err("owned by another user".into());
    }
    let mode = m.permissions().mode();
    if mode & 0o022 != 0 {
        return Err("writable by other users".into());
    }
    if mode & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---- JSON の小さな読み書き(依存を増やさない — ooxml/crypt と同じ流儀) ----

/// ごく浅い JSON の値。この口の語彙(文字列・数・真偽・null・2次元の並び)だけ
#[derive(Debug, Clone, PartialEq)]
pub enum J {
    S(String),
    N(f64),
    B(bool),
    Null,
    A(Vec<J>),
}

pub fn jesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

impl J {
    pub fn to_json(&self) -> String {
        match self {
            J::S(s) => format!("\"{}\"", jesc(s)),
            J::N(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    format!("{n}")
                }
            }
            J::B(b) => b.to_string(),
            J::Null => "null".into(),
            J::A(xs) => {
                format!("[{}]", xs.iter().map(|x| x.to_json()).collect::<Vec<_>>().join(","))
            }
        }
    }
}

/// 1行の JSON オブジェクトから鍵を引く(浅い読み。入れ子の object は読まない)
pub struct Jobj<'a> {
    src: &'a str,
}

impl<'a> Jobj<'a> {
    pub fn parse(src: &'a str) -> Option<Jobj<'a>> {
        let t = src.trim();
        if t.starts_with('{') && t.ends_with('}') {
            Some(Jobj { src: t })
        } else {
            None
        }
    }
    /// "key" の値の始まりの位置(値の1文字目)
    fn value_start(&self, key: &str) -> Option<usize> {
        let pat = format!("\"{}\"", jesc(key));
        let mut from = 0;
        loop {
            let i = self.src[from..].find(&pat)? + from;
            // 鍵の後ろに : が来るか(文字列の中の偶然の一致は雑に弾く)
            let after = &self.src[i + pat.len()..];
            let colon = after.find(|c: char| !c.is_whitespace())?;
            if after[colon..].starts_with(':') {
                let v = &after[colon + 1..];
                let off = v.find(|c: char| !c.is_whitespace())?;
                return Some(i + pat.len() + colon + 1 + off);
            }
            from = i + pat.len();
        }
    }
    pub fn str(&self, key: &str) -> Option<String> {
        let at = self.value_start(key)?;
        let v = &self.src[at..];
        if !v.starts_with('"') {
            return None;
        }
        let mut o = String::new();
        let mut it = v[1..].chars();
        while let Some(c) = it.next() {
            match c {
                '"' => return Some(o),
                '\\' => match it.next()? {
                    'n' => o.push('\n'),
                    'r' => o.push('\r'),
                    't' => o.push('\t'),
                    'u' => {
                        let h: String = (0..4).filter_map(|_| it.next()).collect();
                        if let Ok(cp) = u32::from_str_radix(&h, 16) {
                            if let Some(ch) = char::from_u32(cp) {
                                o.push(ch);
                            }
                        }
                    }
                    c => o.push(c),
                },
                c => o.push(c),
            }
        }
        None
    }
    /// 鍵があるか(値が null でも真)。「渡した項目だけ変える」書式の口が使う
    pub fn has(&self, key: &str) -> bool {
        self.value_start(key).is_some()
    }

    /// 値が null か(鍵が無いなら偽)
    pub fn is_null(&self, key: &str) -> bool {
        self.value_start(key).map(|at| self.src[at..].starts_with("null")).unwrap_or(false)
    }

    /// 数(整数も小数も)。無い・数でないなら None
    pub fn num(&self, key: &str) -> Option<f64> {
        let at = self.value_start(key)?;
        let v = &self.src[at..];
        let end = v
            .find(|c: char| c == ',' || c == '}' || c == ']' || c.is_whitespace())
            .unwrap_or(v.len());
        v[..end].parse().ok()
    }

    /// 真偽。無い・真偽でないなら None
    pub fn bool(&self, key: &str) -> Option<bool> {
        let at = self.value_start(key)?;
        let v = &self.src[at..];
        if v.starts_with("true") {
            Some(true)
        } else if v.starts_with("false") {
            Some(false)
        } else {
            None
        }
    }

    /// 2次元の並び(値は 文字列/数/真偽/null)。"values": [[...],[...]]
    pub fn grid(&self, key: &str) -> Option<Vec<Vec<J>>> {
        let at = self.value_start(key)?;
        let v = &self.src[at..];
        if !v.starts_with('[') {
            return None;
        }
        let mut rows: Vec<Vec<J>> = Vec::new();
        let mut row: Vec<J> = Vec::new();
        let mut depth = 0usize;
        let mut i = 0usize;
        let b = v.as_bytes();
        while i < v.len() {
            let c = b[i] as char;
            match c {
                '[' => {
                    depth += 1;
                    if depth == 2 {
                        row = Vec::new();
                    }
                    i += 1;
                }
                ']' => {
                    if depth == 2 {
                        rows.push(std::mem::take(&mut row));
                    }
                    depth -= 1;
                    i += 1;
                    if depth == 0 {
                        return Some(rows);
                    }
                }
                '"' => {
                    // 文字列
                    let mut o = String::new();
                    i += 1;
                    while i < v.len() {
                        let c = b[i] as char;
                        if c == '\\' {
                            // 逃げ
                            let n = v[i + 1..].chars().next()?;
                            match n {
                                'n' => o.push('\n'),
                                'r' => o.push('\r'),
                                't' => o.push('\t'),
                                'u' => {
                                    let h = v.get(i + 2..i + 6)?;
                                    if let Ok(cp) = u32::from_str_radix(h, 16) {
                                        if let Some(ch) = char::from_u32(cp) {
                                            o.push(ch);
                                        }
                                    }
                                    i += 4;
                                }
                                c => o.push(c),
                            }
                            i += 1 + n.len_utf8();
                        } else if c == '"' {
                            i += 1;
                            break;
                        } else {
                            let ch = v[i..].chars().next()?;
                            o.push(ch);
                            i += ch.len_utf8();
                        }
                    }
                    if depth == 2 {
                        row.push(J::S(o));
                    }
                }
                ',' | ' ' | '\t' | '\n' | '\r' => i += 1,
                _ => {
                    // 数・真偽・null
                    let end = v[i..]
                        .find(|c: char| c == ',' || c == ']' || c.is_whitespace())
                        .map(|e| i + e)
                        .unwrap_or(v.len());
                    let tok = &v[i..end];
                    let j = match tok {
                        "true" => J::B(true),
                        "false" => J::B(false),
                        "null" => J::Null,
                        t => J::N(t.parse().ok()?),
                    };
                    if depth == 2 {
                        row.push(j);
                    }
                    i = end;
                }
            }
        }
        None
    }
}

pub fn err(msg: &str) -> String {
    format!("{{\"err\":\"{}\"}}", jesc(msg))
}

// ---- 口の向こう(アプリが実装する) ----------------------------------------

/// 口の向こうの実装。**gpui を知らない** — 「動いているアプリの都合」を
/// 名前のある数個のメソッドに閉じ込める(切れない部分が名前で見える形)。
/// 既定の実装は「何もしない/断る」— この口に無い動詞は黙って動かない
pub trait Host {
    /// ping の名乗り("calc" 等)
    fn app(&self) -> &'static str;
    fn book(&self) -> &book::Book;
    fn book_mut(&mut self) -> &mut book::Book;
    /// いま出ているシートの添字(ファイルの口なら 0 でよい)
    fn active(&self) -> usize;
    fn path(&self) -> Option<&std::path::Path>;

    /// 打ちかけの確定(calc の commit)。ファイルの口では何もしない
    fn settle(&mut self) {}
    /// 未保存の変更があるか(new/open が黙って捨てないための確認)
    fn dirty(&self) -> bool {
        false
    }
    /// The parts of the open file that could not be read in full (a damaged file)
    fn damaged(&self) -> Vec<String> {
        Vec::new()
    }
    /// データを変えた印
    fn mark_dirty(&mut self) {}
    /// undo の節目を(要るなら)置く。手続きの最中は置かない、はアプリの判断
    fn mark_once(&mut self) {}
    /// 書き込みの後片づけ(行の高さ合わせ等)。written はセルの並び
    fn after_write(&mut self, _si: usize, _written: &[book::Pos]) {}
    /// Report a write (for example "{n} cells" in the status bar).
    /// A file API may stay silent.
    fn wrote(&mut self, _n: usize) {}

    /// この口に無い動詞は既定で断る
    fn new_book(&mut self) -> Result<(), String> {
        Err("この口では new はできません".into())
    }
    fn open(&mut self, _p: &std::path::Path) -> Result<(), String> {
        Err("この口では open はできません".into())
    }
    fn save(&mut self, _p: PathBuf) -> Result<(), String> {
        Err("この口では save はできません".into())
    }
    /// ブックを閉じる(新しい空のブックに戻る)。未保存の確認は口の側で済み
    fn close_book(&mut self) -> Result<(), String> {
        Err("この口では close はできません".into())
    }

    /// アプリの版(ping の返事に載せる)。ファイルの口は名乗らなくてよい
    fn version(&self) -> &'static str {
        ""
    }

    /// いま選んでいる範囲(シート, 左上, 右下)。画面のあるアプリだけが持つ
    fn selection(&self) -> Option<(usize, book::Pos, book::Pos)> {
        None
    }
    /// 選択を動かして見せる。画面のあるアプリだけ
    fn select(&mut self, _si: usize, _a: book::Pos, _b: book::Pos) -> Result<(), String> {
        Err("この口では select はできません".into())
    }
    /// 画面のシートを切り替える。画面のあるアプリだけ
    fn activate_sheet(&mut self, _si: usize) -> Result<(), String> {
        Err("この口では activate はできません".into())
    }
    /// Show a message in the status bar (the progress of a long operation).
    /// Only for apps that have a screen.
    fn set_status(&mut self, _text: &str) -> Result<(), String> {
        Err("この口では status はできません".into())
    }
    /// シートを PDF に。返りは報告の文言(効かせた印刷設定など)
    fn to_pdf(&mut self, _si: usize, _p: &std::path::Path) -> Result<String, String> {
        Err("この口では to_pdf はできません".into())
    }
    /// **ブック全体**を1つの PDF に(頁番号はブック通し)
    fn book_to_pdf(&mut self, _p: &std::path::Path) -> Result<String, String> {
        Err("この口では to_pdf はできません".into())
    }
    /// シートの複製(タブのメニューと同じ作法)。返りは写しの名前
    fn copy_sheet(&mut self, _si: usize, _name: Option<&str>) -> Result<String, String> {
        Err("この口では copy_sheet はできません".into())
    }
    /// シートの削除(同じく)。返りは消した名前
    fn delete_sheet(&mut self, _si: usize) -> Result<String, String> {
        Err("この口では delete_sheet はできません".into())
    }
    /// ウィンドウ枠の固定(いま画面が持っている値。保存で xlsx に載る)
    fn get_freeze(&mut self, _si: usize) -> Result<(u32, u32), String> {
        Err("この口では freeze はできません".into())
    }
    /// ウィンドウ枠の固定を置く。(0, 0) は解除
    fn set_freeze(&mut self, _si: usize, _rows: u32, _cols: u32) -> Result<(), String> {
        Err("この口では freeze はできません".into())
    }
    /// シートを隠す・戻す(最後の見えている1枚は断る、はアプリの作法)
    fn set_sheet_hidden(&mut self, _si: usize, _hidden: bool) -> Result<(), String> {
        Err("この口では visible はできません".into())
    }
    /// 中身に合わせて列幅(col=true)・行高を決める。返りは合わせた本数。
    /// **文字の測りはアプリが持っている**ので、画面のあるアプリだけ
    fn autofit(
        &mut self,
        _si: usize,
        _a: book::Pos,
        _b: book::Pos,
        _col: bool,
    ) -> Result<usize, String> {
        Err("この口では autofit はできません(文字の測りが要ります)".into())
    }

    /// アプリにしか無い命令(calc の ribbon / ui_state)。既定は「知らない」
    fn extra(&mut self, _cmd: &str, _o: &Jobj) -> Option<String> {
        None
    }
}

// ---- 9命令 --------------------------------------------------------------

fn damaged_json(parts: &[String]) -> String {
    J::A(parts.iter().map(|p| J::S(p.clone())).collect()).to_json()
}

/// 1要求を捌く。答えは JSON 1行。
pub fn handle(h: &mut impl Host, line: &str) -> String {
    let Some(o) = Jobj::parse(line) else {
        return err("JSON が読めません");
    };
    let Some(cmd) = o.str("cmd") else {
        return err("cmd がありません");
    };
    match cmd.as_str() {
        "ping" => format!(
            "{{\"ok\":true,\"app\":\"{}\",\"version\":{}}}",
            h.app(),
            J::S(h.version().to_string()).to_json()
        ),
        // ブックの情報(名前・道・シートの一覧・いまのシート)
        "book_info" => {
            let sheets = J::A(h.book().sheets.iter().map(|s| J::S(s.name.clone())).collect());
            format!(
                "{{\"ok\":true,\"path\":{},\"sheets\":{},\"active\":{},\"read_only_rec\":{},\"damaged\":{}}}",
                match h.path() {
                    Some(p) => J::S(p.display().to_string()).to_json(),
                    None => "null".into(),
                },
                sheets.to_json(),
                h.active(),
                h.book().read_only_rec,
                damaged_json(&h.damaged())
            )
        }
        // 新しいブック(未保存の変更があれば断る — 黙って捨てない)
        "new" => {
            h.settle();
            if h.dirty() {
                return err("calc に未保存の変更があります(保存するか、捨ててから)");
            }
            match h.new_book() {
                Ok(()) => "{\"ok\":true}".into(),
                Err(e) => err(&e),
            }
        }
        // ファイルを開く(同じく、未保存があれば断る)
        "open" => {
            let Some(p) = o.str("path") else { return err("path がありません") };
            h.settle();
            if h.dirty() {
                return err("calc に未保存の変更があります(保存するか、捨ててから)");
            }
            match h.open(std::path::Path::new(&p)) {
                // A damaged file opens with what can be read: the caller is told which parts
                Ok(()) if h.damaged().is_empty() => "{\"ok\":true}".into(),
                Ok(()) => format!("{{\"ok\":true,\"damaged\":{}}}", damaged_json(&h.damaged())),
                Err(e) => err(&e),
            }
        }
        // 保存(path 省略はいまの場所へ)
        "save" => {
            h.settle();
            match o.str("path").map(PathBuf::from).or_else(|| h.path().map(|p| p.to_path_buf())) {
                Some(p) => match h.save(p) {
                    Ok(()) => "{\"ok\":true}".into(),
                    Err(e) => err(&e),
                },
                None => err("保存先がありません(path を渡してください)"),
            }
        }
        // 範囲の値を読む(計算済みの値。数は数・文字は文字・空は null)
        "get" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let sh = &h.book().sheets[si];
            let mut rows: Vec<J> = Vec::new();
            for r in a.row..=b.row {
                let mut cols: Vec<J> = Vec::new();
                for c in a.col..=b.col {
                    cols.push(match sh.value(book::Pos::new(r, c)) {
                        book::Value::Number(n) => J::N(n),
                        book::Value::Bool(x) => J::B(x),
                        book::Value::Empty => J::Null,
                        // A moment with a zone goes as a marked string, the same
                        // one Python cell functions return (`\x1d<unix>[<zone>]`);
                        // officework.app.sheet turns it into an aware datetime
                        book::Value::Zoned { unix, zone, .. } => J::S(format!("\u{1d}{unix}[{zone}]")),
                        v => J::S(v.display()),
                    });
                }
                rows.push(J::A(cols));
            }
            format!("{{\"ok\":true,\"values\":{}}}", J::A(rows).to_json())
        }
        // 式を読む(無ければ null)
        "get_formula" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let sh = &h.book().sheets[si];
            let mut rows: Vec<J> = Vec::new();
            for r in a.row..=b.row {
                let mut cols: Vec<J> = Vec::new();
                for c in a.col..=b.col {
                    cols.push(
                        match sh.get(book::Pos::new(r, c)).and_then(|x| x.formula.clone()) {
                            Some(f) => J::S(format!("={f}")),
                            None => J::Null,
                        },
                    );
                }
                rows.push(J::A(cols));
            }
            format!("{{\"ok\":true,\"formulas\":{}}}", J::A(rows).to_json())
        }
        // 範囲へ書く(origin の a1 から values の形ぶん)。
        // 文字列は Cell::input と同じ扱い(=から始まれば式)。1回=1手(Ctrl+Z)
        "set" => {
            let Some(a1) = o.str("a1") else { return err("a1 がありません") };
            let Some(origin) = book::Pos::parse(a1.split(':').next().unwrap_or(&a1)) else {
                return err("a1 が読めません");
            };
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            let Some(grid) = o.grid("values") else { return err("values がありません") };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            h.settle();
            // A large table takes the values together or not at all, with the reason when a
            // value does not fit its column
            if h.book().sheets[si].is_data() {
                let mut items: Vec<(book::Pos, book::Cell)> = Vec::new();
                for (dr, row) in grid.iter().enumerate() {
                    for (dc, v) in row.iter().enumerate() {
                        let p = book::Pos::new(origin.row + dr as u32, origin.col + dc as u32);
                        let mut cell = match v {
                            J::Null => book::Cell::input(""),
                            J::N(x) => book::Cell::input(&J::N(*x).to_json()),
                            J::B(x) => book::Cell::input(if *x { "TRUE" } else { "FALSE" }),
                            J::S(s) => book::Cell::input(s),
                            J::A(_) => return err("values の入れ子が深すぎます"),
                        };
                        // A header takes the text it is given, as a name
                        if p.row == 0 && cell.formula.is_none() && !cell.value.is_empty() {
                            cell.value = book::Value::Text(cell.value.display());
                        }
                        items.push((p, cell));
                    }
                }
                let n = items.len();
                // Judged first, so a refusal leaves no undo point; the point goes before the change
                let judged: Vec<(book::Pos, &book::Cell)> = items.iter().map(|(p, c)| (*p, c)).collect();
                if let Err(why) = h.book().sheets[si].check_put(&judged) {
                    return err(&why);
                }
                h.mark_once();
                if let Err(why) = h.book_mut().sheets[si].put_all(items) {
                    return err(&why);
                }
                book::calc::recalc_all(h.book_mut());
                h.mark_dirty();
                h.wrote(n);
                return format!("{{\"ok\":true,\"cells\":{n}}}");
            }
            h.mark_once();
            let mut n = 0usize;
            let mut written: Vec<book::Pos> = Vec::new();
            for (dr, row) in grid.iter().enumerate() {
                for (dc, v) in row.iter().enumerate() {
                    let p = book::Pos::new(origin.row + dr as u32, origin.col + dc as u32);
                    let sh = &mut h.book_mut().sheets[si];
                    let fmt = sh.get(p).map(|c| c.fmt.clone()).unwrap_or_default();
                    let mut cell = match v {
                        J::Null => book::Cell::input(""),
                        J::N(x) => book::Cell::input(&J::N(*x).to_json()),
                        J::B(x) => book::Cell::input(if *x { "TRUE" } else { "FALSE" }),
                        J::S(s) => book::Cell::input(s),
                        J::A(_) => return err("values の入れ子が深すぎます"),
                    };
                    cell.fmt = fmt; // 書式は据え置く(打ち直しと同じ作法)
                    sh.set(p, cell);
                    written.push(p);
                    n += 1;
                }
            }
            // 見出しを書いたら行を広げる(手で打ったときと同じ扱い)は
            // アプリの後片づけ — いま出ているシートのときだけ、等の判断ごと
            h.after_write(si, &written);
            book::calc::recalc_book(h.book_mut(), si);
            h.mark_dirty();
            h.wrote(n);
            format!("{{\"ok\":true,\"cells\":{n}}}")
        }
        // 左上から地続きの表の大きさ(xlwings の expand='table')
        "expand" => {
            let Some(a1) = o.str("a1") else { return err("a1 がありません") };
            let Some(p) = book::Pos::parse(&a1) else { return err("a1 が読めません") };
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            let sh = &h.book().sheets[si];
            let filled = |r: u32, c: u32| !sh.value(book::Pos::new(r, c)).is_empty();
            let mut hh = 0u32;
            while filled(p.row + hh, p.col) {
                hh += 1;
            }
            let mut w = 0u32;
            while filled(p.row, p.col + w) {
                w += 1;
            }
            format!("{{\"ok\":true,\"rows\":{},\"cols\":{}}}", hh.max(1), w.max(1))
        }
        // 全再計算(xlwings の App.calculate)
        "calculate" => {
            h.settle();
            book::calc::recalc_full(h.book_mut());
            "{\"ok\":true}".into()
        }
        // いま選んでいる範囲(「選んで、Jupyter で加工」の入り方)
        "selection" => match h.selection() {
            Some((si, a, b)) => {
                let name = h.book().sheets[si].name.clone();
                let a1 =
                    if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) };
                format!(
                    "{{\"ok\":true,\"sheet\":{},\"a1\":{}}}",
                    J::S(name).to_json(),
                    J::S(a1).to_json()
                )
            }
            None => err("この口では selection はできません"),
        },
        // 選択を動かして見せる
        "select" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            match h.select(si, a, b) {
                Ok(()) => "{\"ok\":true}".into(),
                Err(e) => err(&e),
            }
        }
        // 画面のシートを切り替える
        "activate_sheet" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            match h.activate_sheet(si) {
                Ok(()) => "{\"ok\":true}".into(),
                Err(e) => err(&e),
            }
        }
        // Show a message in the status bar (the progress of a long operation)
        "status" => {
            let Some(text) = o.str("text") else { return err("text がありません") };
            match h.set_status(&text) {
                Ok(()) => "{\"ok\":true}".into(),
                Err(e) => err(&e),
            }
        }
        // シートを PDF に(印刷設定に従う。効かせた物は note で言う)。
        // whole=true で**ブック全体**を1つに束ねる(頁番号はブック通し)
        "to_pdf" => {
            let Some(p) = o.str("path") else { return err("path がありません") };
            if o.bool("whole").unwrap_or(false) {
                h.settle();
                return match h.book_to_pdf(std::path::Path::new(&p)) {
                    Ok(note) => format!("{{\"ok\":true,\"note\":{}}}", J::S(note).to_json()),
                    Err(e) => err(&e),
                };
            }
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            h.settle();
            match h.to_pdf(si, std::path::Path::new(&p)) {
                Ok(note) => format!("{{\"ok\":true,\"note\":{}}}", J::S(note).to_json()),
                Err(e) => err(&e),
            }
        }
        // Print to a printer of the operating system: the same PDF as to_pdf (one sheet, or
        // whole=true for the book), sent with lp. printer is left out for the system
        // default; copies is 1 or more. A failure carries the spooler's message
        "print" => {
            let printer = o.str("printer").filter(|s| !s.is_empty());
            let copies = o.num("copies").map(|n| n.max(1.0) as u32).unwrap_or(1);
            let whole = o.bool("whole").unwrap_or(false);
            let si = if whole {
                0
            } else {
                match sheet_index(h, &o) {
                    Ok(i) => i,
                    Err(e) => return e,
                }
            };
            h.settle();
            let sent = paper::spool::print_with(
                &pyrun::private_tmp(),
                |p| if whole { h.book_to_pdf(p) } else { h.to_pdf(si, p) }.map(|_| ()),
                printer.as_deref(),
                copies,
                None,
            );
            match sent {
                Ok(note) => format!("{{\"ok\":true,\"note\":{}}}", J::S(note).to_json()),
                Err(e) => err(&e),
            }
        }
        // シートの複製(写しは元の右隣・そこへ移る。名前は省略で「名前 (2)」)
        "copy_sheet" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            let name = o.str("new_name");
            match h.copy_sheet(si, name.as_deref()) {
                Ok(n) => format!("{{\"ok\":true,\"name\":{}}}", J::S(n).to_json()),
                Err(e) => err(&e),
            }
        }
        // シートの削除(最後の1枚は断る。undo は消える — アプリの削除と同じ)
        "delete_sheet" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            match h.delete_sheet(si) {
                Ok(n) => format!("{{\"ok\":true,\"name\":{}}}", J::S(n).to_json()),
                Err(e) => err(&e),
            }
        }
        // ウィンドウ枠の固定。rows / cols を渡せば置く((0,0) は解除)、
        // 渡さなければ今の値を返す
        "freeze" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            let (rows, cols) = (o.num("rows"), o.num("cols"));
            if rows.is_none() && cols.is_none() {
                match h.get_freeze(si) {
                    Ok((r, c)) => format!("{{\"ok\":true,\"rows\":{r},\"cols\":{c}}}"),
                    Err(e) => err(&e),
                }
            } else {
                match h.set_freeze(si, rows.unwrap_or(0.0) as u32, cols.unwrap_or(0.0) as u32)
                {
                    Ok(()) => "{\"ok\":true}".into(),
                    Err(e) => err(&e),
                }
            }
        }
        // シートの表示・非表示。value を渡せば置く、渡さなければ今の値を返す
        "sheet_visible" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            match o.bool("value") {
                None => {
                    format!("{{\"ok\":true,\"visible\":{}}}", !h.book().sheets[si].hidden)
                }
                Some(v) => match h.set_sheet_hidden(si, !v) {
                    Ok(()) => "{\"ok\":true}".into(),
                    Err(e) => err(&e),
                },
            }
        }
        // ブックを閉じる(未保存があれば断る — new / open と同じ作法)
        "close" => {
            h.settle();
            if h.dirty() {
                return err("未保存の変更があります(保存するか、捨ててから)");
            }
            match h.close_book() {
                Ok(()) => "{\"ok\":true}".into(),
                Err(e) => err(&e),
            }
        }
        // シートの表(テーブル)[[名前, 範囲], …]
        // ── 大きな表は polars の物として(2026-09-04。table_schema / table_head /
        // table_query)。表は名前で指す。実体は pivot::table(feature `df` の時だけ)──
        "table_schema" | "table_head" | "table_query" => table_verb(h, cmd.as_str(), &o),
        "sheet_tables" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            let items: Vec<J> = h.book().sheets[si]
                .tables
                .iter()
                .map(|t| {
                    J::A(vec![
                        J::S(t.name.clone()),
                        J::S(format!("{}:{}", t.a.a1(), t.b.a1())),
                    ])
                })
                .collect();
            format!("{{\"ok\":true,\"tables\":{}}}", J::A(items).to_json())
        }
        // 表のデザイン(見出し行の色・縞模様・最初と最後の列)。**画面のボタンと
        // 同じ実装**(typeset::tabledesign)を呼ぶ — 記録した行がそのまま走る
        "table_style" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let Some(what) = o.str("what").and_then(|s| typeset::tabledesign::Deco::from_name(&s))
            else {
                return err("what は header / band_row / band_col / first_col / last_col のどれか");
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            let on = o.bool("on").unwrap_or(true);
            h.settle();
            h.mark_once();
            let n = typeset::tabledesign::deco(&mut h.book_mut().sheets[si], a, b, what, on);
            h.mark_dirty();
            h.wrote(n);
            format!("{{\"ok\":true,\"cells\":{n}}}")
        }
        // 合計行(選択の下に =SUM を足す)。下に中身があれば断る
        "table_total" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            if typeset::tabledesign::below_used(&h.book().sheets[si], a, b) {
                return err("すぐ下の行に中身があります(空けてから — 黙って上書きしません)");
            }
            h.settle();
            h.mark_once();
            let n = typeset::tabledesign::add_total_row(&mut h.book_mut().sheets[si], a, b);
            h.mark_dirty();
            h.wrote(n);
            format!("{{\"ok\":true,\"cells\":{n}}}")
        }
        // 表オブジェクトを外して普通の範囲に戻す(書式と式は残る)
        "table_to_range" => {
            let (si, a, _b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            h.settle();
            h.mark_once();
            match typeset::tabledesign::to_range(&mut h.book_mut().sheets[si], a) {
                None => err("そこに表はありません"),
                Some(name) => {
                    h.mark_dirty();
                    format!("{{\"ok\":true,\"name\":{}}}", J::S(name).to_json())
                }
            }
        }
        // 開いた人に「見るだけ」を勧める旗(鍵ではない)
        "read_only_rec" => {
            let on = o.bool("on").unwrap_or(true);
            h.settle();
            h.mark_once();
            h.book_mut().read_only_rec = on;
            h.mark_dirty();
            format!("{{\"ok\":true,\"on\":{on}}}")
        }
        // 印刷の設定(紙・向き・余白 mm・印刷範囲)
        "page_setup" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            let sh = &h.book().sheets[si];
            let margins = match sh.margins_mm {
                Some((l, r, t, b)) => {
                    format!("[{l},{r},{t},{b}]")
                }
                None => "null".into(),
            };
            let areas = J::A(
                sh.print_areas
                    .iter()
                    .map(|(a, b)| J::S(format!("{}:{}", a.a1(), b.a1())))
                    .collect(),
            );
            // タイトル列は列の名前で返す(openpyxl と同じ "A:B" の形)
            let letter = |c: u32| {
                let a1 = book::Pos::new(0, c).a1();
                a1.trim_end_matches(|ch: char| ch.is_ascii_digit()).to_string()
            };
            format!(
                "{{\"ok\":true,\"paper\":{},\"landscape\":{},\"margins_mm\":{},\"print_area\":{},\"title_rows\":{},\"title_cols\":{}}}",
                match sh.paper_size {
                    Some(c) => J::N(f64::from(c)).to_json(),
                    None => "null".into(),
                },
                sh.landscape,
                margins,
                areas.to_json(),
                match sh.print_title_rows {
                    Some((a, b)) => J::S(format!("{}:{}", a + 1, b + 1)).to_json(),
                    None => "null".into(),
                },
                match sh.print_title_cols {
                    Some((a, b)) => J::S(format!("{}:{}", letter(a), letter(b))).to_json(),
                    None => "null".into(),
                }
            )
        }
        // 印刷の設定を**書く**(2026-08-16。読むだけだったので、レイアウトタブの
        // 操作が記録しても走らなかった)。渡した項目だけ変わる
        "set_page_setup" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            h.settle();
            h.mark_once();
            let sh = &mut h.book_mut().sheets[si];
            if o.has("paper") {
                sh.paper_size = o.num("paper").map(|x| x as u32);
            }
            if o.has("landscape") {
                sh.landscape = o.bool("landscape").unwrap_or(false);
            }
            if o.has("scale") {
                sh.print_scale = o.num("scale").map(|x| x.clamp(10.0, 400.0) as u32);
                if sh.print_scale.is_some() {
                    // 「ページに合わせる」と倍率は両立しない(xlsx も片方だけ)
                    sh.fit_to_w = None;
                    sh.fit_to_h = None;
                }
            }
            if o.has("fit_to_w") {
                sh.fit_to_w = o.num("fit_to_w").map(|x| x as u32);
            }
            if o.has("fit_to_h") {
                sh.fit_to_h = o.num("fit_to_h").map(|x| x as u32);
            }
            if o.has("print_gridlines") {
                sh.print_gridlines = o.bool("print_gridlines").unwrap_or(false);
            }
            if o.has("print_headings") {
                sh.print_headings = o.bool("print_headings").unwrap_or(false);
            }
            // 余白は4つの鍵で受ける(**浅い JSON の読み手に配列は無い** —
            // 依存を増やさない流儀のまま、mm を1つずつ)
            if ["margin_l", "margin_r", "margin_t", "margin_b"].iter().any(|k| o.has(k)) {
                let (l0, r0, t0, b0) = sh.margins_mm.unwrap_or((20.0, 20.0, 20.0, 20.0));
                let mm = |k: &str, now: f32| o.num(k).map(|x| x as f32).unwrap_or(now);
                sh.margins_mm = Some((
                    mm("margin_l", l0),
                    mm("margin_r", r0),
                    mm("margin_t", t0),
                    mm("margin_b", b0),
                ));
            }
            h.mark_dirty();
            "{\"ok\":true}".into()
        }
        // セルのコメント(xlwings の note)。text を渡せば置く、null で消す
        "note" => {
            let (si, a, _) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            if !o.has("text") {
                let t = h.book().sheets[si].comments.get(&a).cloned();
                return format!(
                    "{{\"ok\":true,\"text\":{}}}",
                    match t {
                        Some(v) => J::S(v.flatten()).to_json(),
                        None => "null".into(),
                    }
                );
            }
            if h.book().sheets[si].is_data() {
                return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
            }
            h.settle();
            h.mark_once();
            let sh = &mut h.book_mut().sheets[si];
            match o.str("text").filter(|v| !v.is_empty()) {
                Some(v) => {
                    sh.comments.insert(a, v.into());
                }
                None => {
                    sh.comments.remove(&a);
                }
            }
            h.mark_dirty();
            "{\"ok\":true}".into()
        }
        // セルのリンク。url を渡せば置く、null で消す
        "hyperlink" => {
            let (si, a, _) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            if !o.has("url") {
                let t = h.book().sheets[si].links.get(&a).cloned();
                return format!(
                    "{{\"ok\":true,\"url\":{}}}",
                    match t {
                        Some(v) => J::S(v).to_json(),
                        None => "null".into(),
                    }
                );
            }
            if h.book().sheets[si].is_data() {
                return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
            }
            h.settle();
            h.mark_once();
            let sh = &mut h.book_mut().sheets[si];
            match o.str("url").filter(|v| !v.is_empty()) {
                Some(v) => {
                    sh.links.insert(a, v);
                }
                None => {
                    sh.links.remove(&a);
                }
            }
            h.mark_dirty();
            "{\"ok\":true}".into()
        }
        // The phonetic guide (furigana) of the cells of a range. With none of the keys below the
        // answer is the state of every cell; with some of them, those parts are changed in every
        // text cell of the range. `reading` is a string (null removes it) for every cell and
        // `readings` a grid for cell by cell; `visible` shows or hides the guide; `kind`
        // ("hiragana", "katakana", "katakana_half", "no_conversion") and `align` ("no_control",
        // "left", "center", "distributed") are the settings; `font_name`, `font_size`,
        // `font_bold`, `font_italic` and `font_color` ("RRGGBB") are the font of the guide, and
        // `font_default` makes it follow the text.
        "phonetic" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let keys = [
                "reading", "readings", "visible", "kind", "align", "font_name", "font_size",
                "font_bold", "font_italic", "font_color", "font_default",
            ];
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            if h.book().sheets[si].is_data() {
                return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
            }
            if !keys.iter().any(|k| o.has(k)) {
                let sh = &h.book().sheets[si];
                let mut rows = Vec::new();
                for r in a.row..=b.row {
                    let mut row = Vec::new();
                    for c in a.col..=b.col {
                        row.push(match sh.phonetic_state(book::Pos::new(r, c)) {
                            None => J::Null,
                            Some(st) => {
                                let f = st.look.font.as_ref();
                                J::A(vec![
                                    st.reading.map_or(J::Null, J::S),
                                    J::B(st.visible),
                                    J::S(st.look.kind.name().into()),
                                    J::S(st.look.align.name().into()),
                                    f.and_then(|f| f.name.clone()).map_or(J::Null, J::S),
                                    f.and_then(|f| f.size_pt).map_or(J::Null, |x| J::N(x as f64)),
                                    J::B(f.is_some_and(|f| f.bold)),
                                    J::B(f.is_some_and(|f| f.italic)),
                                    f.and_then(|f| f.color.clone()).map_or(J::Null, J::S),
                                ])
                            }
                        });
                    }
                    rows.push(J::A(row));
                }
                return format!("{{\"ok\":true,\"cells\":{}}}", J::A(rows).to_json());
            }
            let mut ch = book::PhoneticChange::default();
            if o.has("reading") {
                ch.reading = Some(o.str("reading"));
            }
            if o.has("visible") {
                ch.visible = o.bool("visible");
            }
            if let Some(k) = o.str("kind") {
                match book::PhoneticType::from_name(&k) {
                    Some(k) => ch.kind = Some(k),
                    None => return err(&format!("kind「{k}」は使えません(hiragana, katakana, katakana_half, no_conversion)")),
                }
            }
            if let Some(k) = o.str("align") {
                match book::GuideAlign::from_name(&k) {
                    Some(k) => ch.align = Some(k),
                    None => return err(&format!("align「{k}」は使えません(no_control, left, center, distributed)")),
                }
            }
            if o.bool("font_default") == Some(true) {
                ch.font = Some(None);
            } else if ["font_name", "font_size", "font_bold", "font_italic", "font_color"].iter().any(|k| o.has(k)) {
                // The parts that are not named stay as they are
                let sh = &h.book().sheets[si];
                let mut f = book::phonetic_look_of(sh, a).font.unwrap_or_default();
                if o.has("font_name") {
                    f.name = o.str("font_name");
                }
                if o.has("font_size") {
                    f.size_pt = o.num("font_size").map(|x| x as f32);
                }
                if o.has("font_bold") {
                    f.bold = o.bool("font_bold").unwrap_or(false);
                }
                if o.has("font_italic") {
                    f.italic = o.bool("font_italic").unwrap_or(false);
                }
                if o.has("font_color") {
                    f.color = o.str("font_color");
                }
                ch.font = Some(Some(f));
            }
            let readings = o.grid("readings");
            h.settle();
            h.mark_once();
            let sh = &mut h.book_mut().sheets[si];
            let (mut done, mut no_reading) = (0usize, 0usize);
            for r in a.row..=b.row {
                for c in a.col..=b.col {
                    let mut one = ch.clone();
                    if let Some(g) = &readings {
                        one.reading = match g.get((r - a.row) as usize).and_then(|row| row.get((c - a.col) as usize)) {
                            Some(J::S(t)) => Some(Some(t.clone())),
                            Some(J::Null) => Some(None),
                            _ => None,
                        };
                    }
                    match sh.change_phonetic(book::Pos::new(r, c), &one) {
                        Ok(()) => done += 1,
                        Err(book::PhoneticSkip::NoReading) => no_reading += 1,
                        Err(book::PhoneticSkip::NotText) => {}
                    }
                }
            }
            if done == 0 && no_reading > 0 {
                return err("ふりがなの読みがありません(先に読みを入れるか、set_phonetic で辞書の読みを付けてください)");
            }
            if done == 0 {
                return err("文字列のセルがありません");
            }
            h.mark_dirty();
            format!("{{\"ok\":true,\"changed\":{done},\"skipped\":{no_reading}}}")
        }
        // Gives the cells of a range with text the reading of the dictionary (Excel's
        // `Range.SetPhonetic`). `show` shows the guide too; a cell that has a reading is kept
        // when `overwrite` is false. A cell with no kanji, or with a kanji the dictionary does
        // not know, is left as it is.
        "set_phonetic" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            if h.book().sheets[si].is_data() {
                return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
            }
            let show = o.bool("show").unwrap_or(false);
            let overwrite = o.bool("overwrite").unwrap_or(true);
            h.settle();
            h.mark_once();
            let sh = &mut h.book_mut().sheets[si];
            let (mut done, mut skipped) = (0usize, 0usize);
            for r in a.row..=b.row {
                for c in a.col..=b.col {
                    let p = book::Pos::new(r, c);
                    let Some(st) = sh.phonetic_state(p) else { continue };
                    if st.reading.is_some() && !overwrite {
                        skipped += 1;
                        continue;
                    }
                    let text = match sh.get(p).map(|c| &c.value) {
                        Some(book::Value::Text(t)) => t.clone(),
                        _ => continue,
                    };
                    let Some((reading, complete)) = lang::ja::yomi::katakana_reading(&text) else {
                        return err("読みの辞書が入っていません(officework-yomi を入れるか、OFFICEWORK_YOMI で辞書のファイルを指してください)");
                    };
                    let same = lang::ja::yomi::kata_to_hira(&reading) == lang::ja::yomi::kata_to_hira(&text);
                    if !complete || same {
                        skipped += 1;
                        continue;
                    }
                    let ch = book::PhoneticChange {
                        reading: Some(Some(reading)),
                        visible: show.then_some(true),
                        ..Default::default()
                    };
                    if sh.change_phonetic(p, &ch).is_ok() {
                        done += 1;
                    }
                }
            }
            h.mark_dirty();
            format!("{{\"ok\":true,\"set\":{done},\"skipped\":{skipped}}}")
        }
        // 行・列のグループ化。level を渡せば掛ける(0 で外す)、hidden で畳む
        "group" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let rows = o.str("axis").as_deref() != Some("columns");
            let level = o.num("level").unwrap_or(1.0).clamp(0.0, 7.0) as u8;
            let hidden = o.bool("hidden").unwrap_or(false);
            h.settle();
            h.mark_once();
            let sh = &mut h.book_mut().sheets[si];
            let range: Vec<u32> = if rows {
                (a.row..=b.row).collect()
            } else {
                (a.col..=b.col).collect()
            };
            for k in range {
                let (outline, hid) = if rows {
                    (&mut sh.row_outline, &mut sh.row_hidden)
                } else {
                    (&mut sh.col_outline, &mut sh.col_hidden)
                };
                if level == 0 {
                    outline.remove(&k);
                    hid.remove(&k);
                } else {
                    outline.insert(k, level);
                    if hidden {
                        hid.insert(k);
                    } else {
                        hid.remove(&k);
                    }
                }
            }
            h.mark_dirty();
            "{\"ok\":true}".into()
        }
        // 配列式(スピル)か。左上のセルで見る
        "array_info" => {
            let (si, a, _) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let sh = &h.book().sheets[si];
            match sh.cse.get(&a) {
                Some((rows, cols)) => {
                    let f = sh
                        .get(a)
                        .and_then(|c| c.formula.clone())
                        .map(|f| format!("={f}"))
                        .unwrap_or_default();
                    format!(
                        "{{\"ok\":true,\"has_array\":true,\"formula\":{},\"rows\":{rows},\"cols\":{cols}}}",
                        J::S(f).to_json()
                    )
                }
                None => "{\"ok\":true,\"has_array\":false}".into(),
            }
        }
        // 範囲の紙の上の場所と大きさ(ポイント)。列幅・行高から測る —
        // 画面の画素ではなくモデルの寸法(画像・図形の置き場所の計算に使う)
        "layout" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let sh = &h.book().sheets[si];
            // The column's width in points, from the sheet's millimetres and
            // the workbook's conversion (the same the screen and the print use)
            let basis = h.book().col_basis;
            let col_pt = |c: u32| -> f64 { f64::from(sh.col_haba_mm(c, &basis)) * 72.0 / 25.4 };
            let row_pt = |r: u32| -> f64 {
                f64::from(sh.row_height.get(&r).copied().or(sh.default_row_height).unwrap_or(book::DEFAULT_ROW_PT))
            };
            let left: f64 = (0..a.col).map(col_pt).sum();
            let top: f64 = (0..a.row).map(row_pt).sum();
            let width: f64 = (a.col..=b.col).map(col_pt).sum();
            let height: f64 = (a.row..=b.row).map(row_pt).sum();
            format!(
                "{{\"ok\":true,\"left\":{left},\"top\":{top},\"width\":{width},\"height\":{height}}}"
            )
        }
        // 範囲を動かす(切り取って貼る)。**外から指す式は付いて動く**
        "move_range" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            let dr = o.num("rows").unwrap_or(0.0) as i64;
            let dc = o.num("cols").unwrap_or(0.0) as i64;
            if a.row as i64 + dr < 0 || a.col as i64 + dc < 0 {
                return err("紙の外(0行・0列より上)へは動かせません");
            }
            let translate = o.bool("translate").unwrap_or(false);
            h.settle();
            h.mark_once();
            let n = h.book_mut().sheets[si].move_range(a, b, dr, dc, translate);
            book::calc::recalc_book(h.book_mut(), si);
            h.mark_dirty();
            format!("{{\"ok\":true,\"cells\":{n}}}")
        }
        // 中身に合わせて列幅・行高を決める(リボンの「自動調整」と同じ測り)
        "autofit" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let col = o.str("axis").as_deref() != Some("rows");
            h.settle();
            h.mark_once();
            match h.autofit(si, a, b, col) {
                Ok(n) => {
                    if n > 0 {
                        h.mark_dirty();
                    }
                    format!("{{\"ok\":true,\"count\":{n}}}")
                }
                Err(e) => err(&e),
            }
        }
        // 行・列を挿す/抜く(丸ごと)。**残った式の参照が付いて動く** —
        // 明細の行を増やす操作そのもの。count は枚数(既定 1)
        "insert_rows" | "delete_rows" | "insert_cols" | "delete_cols" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            // at は行なら "3"(1起点)か "A3"、列なら "C" か "C3"
            let Some(at) = o.str("at") else { return err("at がありません") };
            let rows = cmd.ends_with("rows");
            let idx = if rows {
                match at.trim().parse::<u32>() {
                    Ok(n) if n >= 1 => n - 1,
                    _ => match book::Pos::parse(&at) {
                        Some(p) => p.row,
                        None => return err(&format!("行の指し方が読めません: {at:?}")),
                    },
                }
            } else {
                match book::Pos::parse(&format!("{}1", at.trim())) {
                    Some(p) => p.col,
                    None => match book::Pos::parse(&at) {
                        Some(p) => p.col,
                        None => return err(&format!("列の指し方が読めません: {at:?}")),
                    },
                }
            };
            let count = o.num("count").unwrap_or(1.0).max(1.0) as u32;
            h.settle();
            // A large table has its header in row 1 and keeps at least one column
            if let Some(d) = &h.book().sheets[si].data {
                let (nr, nc) = (d.rows() as u32, d.cols() as u32);
                let why = match cmd.as_str() {
                    "insert_rows" if idx == 0 => Some("大きな表の 1 行目は見出しです。見出しの上には行を挿入できません"),
                    "delete_rows" if idx == 0 => Some("大きな表の見出しの行は削除できません"),
                    "insert_rows" if idx > nr + 1 => Some("大きな表の外です"),
                    "delete_rows" if idx.saturating_add(count) > nr + 1 => Some("大きな表の外です"),
                    "insert_cols" if idx > nc => Some("大きな表の外です"),
                    "delete_cols" if idx.saturating_add(count) > nc => Some("大きな表の外です"),
                    "delete_cols" if count >= nc => Some("最後の列は削除できません"),
                    _ => None,
                };
                if let Some(w) = why {
                    return err(w);
                }
            }
            h.mark_once();
            let sh = &mut h.book_mut().sheets[si];
            for _ in 0..count {
                match cmd.as_str() {
                    "insert_rows" => sh.insert_row(idx),
                    "delete_rows" => sh.remove_row(idx),
                    "insert_cols" => sh.insert_col(idx),
                    _ => sh.remove_col(idx),
                }
            }
            book::calc::recalc_book(h.book_mut(), si);
            h.mark_dirty();
            format!("{{\"ok\":true,\"count\":{count}}}")
        }
        // シートの画像の一覧 [[留めたセル, 幅px, 高さpx], …]
        // (開いた帳票にあった物と、Python が貼った物の両方)
        "pictures" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            let sh = &h.book().sheets[si];
            let items: Vec<J> = sh
                .images
                .iter()
                .chain(sh.images_new.iter())
                .map(|im| {
                    J::A(vec![
                        J::S(im.at.a1()),
                        J::N(f64::from(im.width_px)),
                        J::N(f64::from(im.height_px)),
                    ])
                })
                .collect();
            format!("{{\"ok\":true,\"pictures\":{}}}", J::A(items).to_json())
        }
        // 画像(PNG / JPEG)をシートに浮かべる。data は16進の bytes。
        // アプリの「挿入 > グラフ」と同じ道 — matplotlib の絵が Python から
        // 実機のシートに浮かぶ(DESIGN「calc の分業」の筋)
        "add_image" => {
            let Some(hexdata) = o.str("data") else { return err("data がありません") };
            let Some(data) = unhex(&hexdata) else {
                return err("data が16進として読めません");
            };
            let Some((w, hh)) = image_px(&data) else {
                return err("PNG / JPEG として読めない(大きさが測れない)");
            };
            let (si, a, _) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            // 実寸を既定に、片方だけ渡されたら縦横比を保って合わせる
            let (w0, h0) = (w as f32, hh as f32);
            let (width, height) = match (o.num("width_px"), o.num("height_px")) {
                (Some(wq), Some(hq)) => (wq as f32, hq as f32),
                (Some(wq), None) => (wq as f32, wq as f32 * h0 / w0),
                (None, Some(hq)) => (hq as f32 * w0 / h0, hq as f32),
                (None, None) => (w0, h0),
            };
            h.settle();
            h.mark_once();
            h.book_mut().sheets[si].images_new.push(book::SheetImage {
                file: String::new(),
                at: a,
                dx_px: 0.0,
                dy_px: 0.0,
                width_px: width,
                height_px: height,
                data,
                z: 0,
            });
            h.mark_dirty();
            format!("{{\"ok\":true,\"width_px\":{width},\"height_px\":{height}}}")
        }
        // 名前付き範囲の一覧 [[シート, 名前, 参照], …](全シート)
        "names" => {
            let items: Vec<J> = h
                .book()
                .sheets
                .iter()
                .flat_map(|s| {
                    s.names.iter().map(|d| {
                        let (n, r) = (&d.name, &d.range);
                        J::A(vec![J::S(s.name.clone()), J::S(n.clone()), J::S(r.clone())])
                    })
                })
                .collect();
            format!("{{\"ok\":true,\"names\":{}}}", J::A(items).to_json())
        }
        // 名前を定義する(同じ名前はどのシートの物でも置き換え)。式が追随する
        "define_name" => {
            let Some(name) = o.str("name") else { return err("name がありません") };
            if name.is_empty() || name.contains([' ', '!', ':']) {
                return err(&format!("名前に空白・! ・: は使えない: {name:?}"));
            }
            let (si, a, b_) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let reference =
                if a == b_ { a.a1() } else { format!("{}:{}", a.a1(), b_.a1()) };
            h.settle();
            h.mark_once();
            for s in h.book_mut().sheets.iter_mut() {
                s.names.retain(|d| d.name != name);
            }
            h.book_mut().sheets[si].names.push(book::DefinedName::new(name, reference));
            book::calc::recalc_book(h.book_mut(), si);
            h.mark_dirty();
            "{\"ok\":true}".into()
        }
        // 名前を消す(どのシートの物でも)。式は #NAME? になる — 黙って残さない
        "delete_name" => {
            let Some(name) = o.str("name") else { return err("name がありません") };
            h.settle();
            h.mark_once();
            let mut removed = false;
            for s in h.book_mut().sheets.iter_mut() {
                let before = s.names.len();
                s.names.retain(|d| d.name != name);
                removed |= s.names.len() != before;
            }
            if removed {
                let si = h.active();
                book::calc::recalc_book(h.book_mut(), si);
                h.mark_dirty();
            }
            format!("{{\"ok\":true,\"removed\":{removed}}}")
        }
        // 結合の一覧(["B2","C3"] の対の並び — pysheet の merges と同じ形)
        "merges" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            let pairs = J::A(
                h.book().sheets[si]
                    .merges
                    .iter()
                    .map(|(a, b)| J::A(vec![J::S(a.a1()), J::S(b.a1())]))
                    .collect(),
            );
            format!("{{\"ok\":true,\"merges\":{}}}", pairs.to_json())
        }
        // 結合する(家の作法 — アプリの結合と同じ typeset::book の merge)
        "merge" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            if h.book().sheets[si].is_data() {
                return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
            }
            h.settle();
            h.mark_once();
            let promoted = h.book_mut().sheets[si].merge(a, b);
            book::calc::recalc_book(h.book_mut(), si);
            h.mark_dirty();
            format!("{{\"ok\":true,\"promoted\":{promoted}}}")
        }
        // 範囲に掛かる結合を解く(xlwings の unmerge と同じ「掛かる物は全部」)
        "unmerge" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            h.settle();
            h.mark_once();
            let n = h.book_mut().sheets[si].unmerge(a, b);
            if n > 0 {
                h.mark_dirty();
            }
            format!("{{\"ok\":true,\"removed\":{n}}}")
        }
        // セルを含む結合の範囲(無ければセル自身 — xlwings の merge_area)
        "merge_area" => {
            let (si, a, _) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let sh = &h.book().sheets[si];
            let a1 = match sh.merges.iter().find(|(x, y)| {
                (x.row..=y.row).contains(&a.row) && (x.col..=y.col).contains(&a.col)
            }) {
                Some((x, y)) => format!("{}:{}", x.a1(), y.a1()),
                None => a.a1(),
            };
            format!("{{\"ok\":true,\"a1\":{}}}", J::S(a1).to_json())
        }
        // 中身を消す。clear_contents は値と式だけ(書式は据え置き — set の
        // Null と同じ道)、clear は書式ごと。a1 省略はシート全部。
        // 結合は消さない(結合を解くのは unmerge の仕事)
        "clear" | "clear_contents" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            let span = match o.str("a1") {
                Some(a1) => {
                    let mut it = a1.split(':');
                    let a = match it.next().and_then(book::Pos::parse) {
                        Some(p) => p,
                        None => return err("a1 が読めません"),
                    };
                    let b = match it.next() {
                        Some(t) => match book::Pos::parse(t) {
                            Some(p) => p,
                            None => return err("a1 が読めません"),
                        },
                        None => a,
                    };
                    Some((a, b))
                }
                None => None,
            };
            h.settle();
            // On a large table the cells of the range (the whole table when no range is
            // given) become empty. The header cannot be emptied: the column needs its name.
            if let Some(d) = &h.book().sheets[si].data {
                let (nr, nc) = (d.rows() as u32 + 1, d.cols() as u32);
                let (a, b) = span.unwrap_or((book::Pos::new(0, 0), book::Pos::new(nr - 1, nc - 1)));
                let (a, b) = (
                    book::Pos::new(a.row.min(b.row), a.col.min(b.col)),
                    book::Pos::new(a.row.max(b.row).min(nr - 1), a.col.max(b.col).min(nc - 1)),
                );
                if a.row >= nr || a.col >= nc {
                    return err("大きな表の外です");
                }
                let mut items: Vec<(book::Pos, book::Cell)> = Vec::new();
                for r in a.row..=b.row {
                    for c in a.col..=b.col {
                        items.push((book::Pos::new(r, c), book::Cell::default()));
                    }
                }
                let n = items.len();
                // Judged first, so a refusal leaves no undo point; the point goes before the change
                let judged: Vec<(book::Pos, &book::Cell)> = items.iter().map(|(p, c)| (*p, c)).collect();
                if let Err(why) = h.book().sheets[si].check_put(&judged) {
                    return err(&why);
                }
                h.mark_once();
                if let Err(why) = h.book_mut().sheets[si].put_all(items) {
                    return err(&why);
                }
                book::calc::recalc_all(h.book_mut());
                h.mark_dirty();
                h.wrote(n);
                return format!("{{\"ok\":true,\"cells\":{n}}}");
            }
            h.mark_once();
            let everything = cmd == "clear";
            let sh = &mut h.book_mut().sheets[si];
            let keys: Vec<book::Pos> = sh
                .cells
                .keys()
                .filter(|p| match span {
                    Some((a, b)) => {
                        (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
                    }
                    None => true,
                })
                .cloned()
                .collect();
            let n = keys.len();
            for p in keys {
                if everything {
                    sh.cells.remove(&p);
                } else {
                    // 書式は据え置きで、値と式だけ消す(set の Null と同じ)
                    let fmt = sh.get(p).map(|c| c.fmt.clone()).unwrap_or_default();
                    let mut cell = book::Cell::input("");
                    cell.fmt = fmt;
                    sh.set(p, cell);
                }
            }
            book::calc::recalc_book(h.book_mut(), si);
            h.mark_dirty();
            h.wrote(n);
            format!("{{\"ok\":true,\"cells\":{n}}}")
        }
        // 書式を読む(左上のセル。持っている項目だけ返る — pysheet の fmt と同じ鍵)
        "get_fmt" => {
            let (si, a, _) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let sh = &h.book().sheets[si];
            let mut out: Vec<String> = vec!["\"ok\":true".into()];
            if let Some(c) = sh.get(a) {
                let f = &c.fmt;
                for (k, on) in [
                    ("bold", f.bold),
                    ("italic", f.italic),
                    ("underline", f.underline),
                    ("strike", f.strike),
                    ("wrap", f.wrap),
                    ("shrink", f.shrink),
                    ("subscript", f.subscript),
                    ("rtl_text", f.rtl_text),
                    ("formula_hidden", f.formula_hidden),
                ] {
                    if on {
                        out.push(format!("\"{k}\":true"));
                    }
                }
                if let Some(v) = &f.font {
                    out.push(format!("\"font\":{}", J::S(v.clone()).to_json()));
                }
                if let Some(sc) = f.size_c {
                    out.push(format!("\"size\":{}", sc as f64 / 100.0));
                }
                if let Some(v) = &f.color {
                    out.push(format!("\"color\":{}", J::S(v.clone()).to_json()));
                }
                if let Some(v) = &f.fill {
                    out.push(format!("\"fill\":{}", J::S(v.clone()).to_json()));
                }
                if let Some(v) = &f.number_format {
                    out.push(format!("\"number_format\":{}", J::S(v.clone()).to_json()));
                }
                if let Some(v) = f.align.as_xlsx() {
                    out.push(format!("\"horizontal\":\"{v}\""));
                }
                if let Some(v) = f.valign.as_xlsx() {
                    out.push(format!("\"vertical\":\"{v}\""));
                }
                if f.indent > 0 {
                    out.push(format!("\"indent\":{}", f.indent));
                }
                if let Some(v) = f.rotation {
                    out.push(format!("\"rotation\":{v}"));
                }
                // ロックは**既定が真**なので、外れているときだけ言う
                if f.unlocked {
                    out.push("\"locked\":false".into());
                }
            }
            format!("{{{}}}", out.join(","))
        }
        // 書式を書く(範囲の全セル。**渡した項目だけ**変わり、null は消す)
        "set_fmt" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            if h.book().sheets[si].is_data() {
                return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
            }
            h.settle();
            h.mark_once();
            let sh = &mut h.book_mut().sheets[si];
            for r in a.row..=b.row {
                for c in a.col..=b.col {
                    let p = book::Pos::new(r, c);
                    let mut cell = sh.get(p).cloned().unwrap_or_else(|| book::Cell::input(""));
                    let f = &mut cell.fmt;
                    if o.has("bold") {
                        f.bold = o.bool("bold").unwrap_or(false);
                    }
                    if o.has("italic") {
                        f.italic = o.bool("italic").unwrap_or(false);
                    }
                    if o.has("underline") {
                        f.underline = o.bool("underline").unwrap_or(false);
                    }
                    if o.has("strike") {
                        f.strike = o.bool("strike").unwrap_or(false);
                    }
                    if o.has("wrap") {
                        f.wrap = o.bool("wrap").unwrap_or(false);
                    }
                    if o.has("shrink") {
                        f.shrink = o.bool("shrink").unwrap_or(false);
                    }
                    if o.has("font") {
                        f.font = o.str("font");
                    }
                    if o.has("size") {
                        f.size_c = o.num("size").map(|x| (x * 100.0).round() as u32);
                    }
                    if o.has("color") {
                        f.color = o.str("color");
                        f.color_theme = None;
                    }
                    if o.has("fill") {
                        f.fill = o.str("fill");
                        f.fill_theme = None;
                    }
                    if o.has("number_format") {
                        f.number_format = o.str("number_format");
                    }
                    if o.has("horizontal") {
                        f.align = o
                            .str("horizontal")
                            .map(|x| book::HAlign::from_xlsx(&x))
                            .unwrap_or_default();
                    }
                    if o.has("vertical") {
                        f.valign = o
                            .str("vertical")
                            .map(|x| book::VAlign::from_xlsx(&x))
                            .unwrap_or_default();
                    }
                    // **記録した操作が走るために足した**(2026-08-16)。
                    // 下付き・右横書き・字下げ・文字の向き・ロック・式を隠す
                    if o.has("subscript") {
                        f.subscript = o.bool("subscript").unwrap_or(false);
                    }
                    if o.has("rtl_text") {
                        f.rtl_text = o.bool("rtl_text").unwrap_or(false);
                    }
                    if o.has("indent") {
                        f.indent = o.num("indent").unwrap_or(0.0).clamp(0.0, 250.0) as u8;
                    }
                    if o.has("rotation") {
                        f.rotation = o.num("rotation").map(|x| x as i32);
                    }
                    if o.has("locked") {
                        f.unlocked = !o.bool("locked").unwrap_or(true);
                    }
                    if o.has("formula_hidden") {
                        f.formula_hidden = o.bool("formula_hidden").unwrap_or(false);
                    }
                    sh.set(p, cell);
                }
            }
            h.mark_dirty();
            "{\"ok\":true}".into()
        }
        // 書式を消す(値は残る)。a1 省略はシート全部
        "clear_formats" => {
            let si = match sheet_index(h, &o) {
                Ok(i) => i,
                Err(e) => return e,
            };
            if h.book().sheets[si].protected {
                return err("シートが保護されています");
            }
            if h.book().sheets[si].is_data() {
                return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
            }
            h.settle();
            h.mark_once();
            let sh = &mut h.book_mut().sheets[si];
            let span = o.str("a1").and_then(|a1| {
                let mut it = a1.split(':');
                let a = it.next().and_then(book::Pos::parse)?;
                Some((a, it.next().and_then(book::Pos::parse).unwrap_or(a)))
            });
            let keys: Vec<book::Pos> = sh
                .cells
                .keys()
                .filter(|p| match span {
                    Some((a, b)) => {
                        (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
                    }
                    None => true,
                })
                .cloned()
                .collect();
            let n = keys.len();
            for p in keys {
                let mut cell = sh.get(p).cloned().unwrap_or_default();
                cell.fmt = Default::default();
                sh.set(p, cell);
            }
            h.mark_dirty();
            format!("{{\"ok\":true,\"cells\":{n}}}")
        }
        // 列幅(字数)・行高(ポイント)。value を渡せば範囲の列・行に置く、
        // 渡さなければ「全部同じならその値、まちまちなら null」(xlwings と同じ)
        "col_width" | "row_height" => {
            let (si, a, b) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let cols = cmd == "col_width";
            match o.num("value") {
                Some(v) => {
                    h.settle();
                    h.mark_once();
                    let basis = h.book().col_basis;
                    let sh = &mut h.book_mut().sheets[si];
                    if cols {
                        // The command speaks Excel's digits, as the xlsx does
                        for c in a.col..=b.col {
                            sh.set_col_xlsx(c, v as f32, &basis);
                        }
                    } else {
                        for r in a.row..=b.row {
                            sh.row_height.insert(r, v as f32);
                        }
                    }
                    h.mark_dirty();
                    "{\"ok\":true}".into()
                }
                None => {
                    let basis = h.book().col_basis;
                    let sh = &h.book().sheets[si];
                    let vals: Vec<Option<f32>> = if cols {
                        // Answered in Excel's digits, the unit the command takes
                        (a.col..=b.col)
                            .map(|c| sh.col_xlsx_to_write(c, &basis).or(sh.default_col_xlsx_to_write(&basis)))
                            .collect()
                    } else {
                        (a.row..=b.row)
                            .map(|r| sh.row_height.get(&r).copied().or(sh.default_row_height))
                            .collect()
                    };
                    let same = vals.windows(2).all(|w| w[0] == w[1]);
                    match (same, vals.first().copied().flatten()) {
                        (true, Some(v)) => format!("{{\"ok\":true,\"value\":{v}}}"),
                        _ => "{\"ok\":true,\"value\":null}".into(),
                    }
                }
            }
        }
        // Ctrl+矢印相当(xlwings の end)。端は使っている範囲まで —
        // Excel の 1048576 行目には飛ばない(そこに用は無い)
        "end" => {
            let (si, a, _) = match target(h, &o) {
                Ok(t) => t,
                Err(e) => return e,
            };
            let Some(dir) = o.str("direction") else { return err("direction がありません") };
            let (dr, dc): (i64, i64) = match dir.as_str() {
                "up" => (-1, 0),
                "down" => (1, 0),
                "left" => (0, -1),
                "right" => (0, 1),
                _ => return err("direction は up / down / left / right"),
            };
            let sh = &h.book().sheets[si];
            let (rows, cols) = sh.extent();
            let (lim_r, lim_c) = (rows.max(1) as i64 - 1, cols.max(1) as i64 - 1);
            let inside = |r: i64, c: i64| r >= 0 && c >= 0 && r <= lim_r && c <= lim_c;
            let filled = |r: i64, c: i64| {
                inside(r, c) && !sh.value(book::Pos::new(r as u32, c as u32)).is_empty()
            };
            let (mut r, mut c) = (a.row as i64, a.col as i64);
            if filled(r, c) && filled(r + dr, c + dc) {
                // 地続きの最後まで
                while filled(r + dr, c + dc) {
                    r += dr;
                    c += dc;
                }
            } else {
                // 次の埋まったセルへ。無ければ使っている範囲の端
                loop {
                    if !inside(r + dr, c + dc) {
                        break;
                    }
                    r += dr;
                    c += dc;
                    if filled(r, c) {
                        break;
                    }
                }
            }
            let p = book::Pos::new(r.max(0) as u32, c.max(0) as u32);
            format!("{{\"ok\":true,\"a1\":{}}}", J::S(p.a1()).to_json())
        }
        other => match h.extra(other, &o) {
            Some(resp) => resp,
            None => err(&format!("知らない cmd: {other}")),
        },
    }
}

// ---- 共有の道具(calc と writer の写経を1本に。2026-08-12 段A) ----------
//
// 同名の関数が両アプリに写されていて、5つは既にずれていた(訳の抜け・
// 直しの入り忘れ)。**本体はここ、訳(ui::t!)と gpui は各アプリの包み**
// — run_with_timeout と同じ型。

/// 本文のフォント。**同梱せず、システムから探す**
/// (埋め込むと実行ファイルがフォントを配ることになり、免許の表示義務も付く)。
///
/// 起動時に一度だけ読み、以後は借りて使う。
/// 見つからなければ**その場で止める** — 日本語が豆腐になった画面を
/// 「動いている」と見せない。
pub fn font_data() -> &'static [u8] {
    try_font_data().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    })
}

/// **書体を探す。無ければ理由を返す。**
///
/// [`font_data`] はアプリ向けで、見つからなければプロセスごと止めます。
/// 画面のあるアプリはそれでよいのですが、**ライブラリとして呼ばれたときに
/// 止めてはいけません** — Python から PDF を作ろうとした人が、例外も
/// 出ないまま死にます。書体の入っていない Linux のサーバーでは普通に
/// 起きます(2026-08-28)。
pub fn try_font_data() -> Result<&'static [u8], String> {
    static FONT: std::sync::OnceLock<Result<Vec<u8>, String>> = std::sync::OnceLock::new();
    FONT.get_or_init(|| {
        // 文書が書体を指定していればそれを、無ければ機械にある日本語フォントを
        let (fam, _) = typeset::font::for_document(None)?;
        typeset::font::load(fam)
    })
    .as_deref()
    .map_err(|e| {
        format!(
            "{e}\n\nPDF を作るには日本語の書体が1つ要ります。\
             Debian / Ubuntu なら `apt install fonts-noto-cjk`、\
             Red Hat 系なら `dnf install google-noto-sans-cjk-fonts` で入ります。"
        )
    })
}

/// **ブックの字が全部組める書体。** 紙(PDF / PNG)の1本目に使います。
///
/// [`try_font_data`] は画面の言語だけで選ぶので、英語の設定の Mac では
/// Helvetica や Times になり、日本語のブックの PDF が全部 □ で出ました
/// (2026-09-08、Excel の PDF と並べて見つけた。5枚とも)。文書の PDF は
/// 前から字を見て選んでいる(`paper::layout_doc`)ので、表も同じにします
pub fn font_for_book(b: &book::Book) -> Result<Vec<u8>, String> {
    typeset::font::load(book_family(b)?)
}

/// The family that can set every letter the book prints: the book's default font when it can,
/// else one for the scripts in the text. The text is that of the cells (as their number format
/// shows it), the headers and footers, and the sheet names (`&A`); the text of the shapes has a
/// family of its own ([`shape_family`]), so that it does not move the lines of the cells. A symbol the
/// family lacks (the ▲ of a number format in a Latin face) takes the Japanese family this
/// machine sets a document with no font in
pub fn book_family(b: &book::Book) -> Result<&'static typeset::font::Family, String> {
    let mut ji: std::collections::BTreeSet<char> = Default::default();
    let b = b.expanded();
    for s in &b.sheets {
        ji.extend(s.name.chars());
        for c in s.cells.values() {
            match (&c.value, &c.fmt.number_format) {
                (_, Some(code)) if !code.is_ascii() => {
                    ji.extend(book::format_value(&c.value, Some(code), b.date1904).chars());
                }
                (book::Value::Text(t), _) => ji.extend(t.chars()),
                _ => {}
            }
        }
        let hf = [&s.header, &s.footer, &s.header_even, &s.footer_even, &s.header_first, &s.footer_first];
        ji.extend(hf.into_iter().flatten().flat_map(|t| t.chars()));
    }
    let want = b.default_font.as_ref().map(|(n, _)| n.as_str()).filter(|n| !n.is_empty());
    family_for(want, &ji)
}

/// The family for the letters of the shapes that the family of a run lacks; `None` when no sheet
/// has text in a shape
pub fn shape_family(b: &book::Book) -> Option<&'static typeset::font::Family> {
    let ji: std::collections::BTreeSet<char> = b.sheets.iter()
        .flat_map(|s| s.shapes.iter().chain(s.shapes_new.iter()))
        .flat_map(|sp| sp.text.iter().flat_map(|t| t.chars()))
        .filter(|c| *c != book::LINE_BREAK)
        .collect();
    if ji.is_empty() {
        return None;
    }
    let want = b.default_font.as_ref().map(|(n, _)| n.as_str()).filter(|n| !n.is_empty());
    family_for(want, &ji).ok()
}

fn family_for(want: Option<&str>, ji: &std::collections::BTreeSet<char>) -> Result<&'static typeset::font::Family, String> {
    let (fam, _) = typeset::font::for_text(want, ji.iter().copied())?;
    if !typeset::font::covers(fam, ji.iter().copied()) {
        let (other, _) = typeset::font::for_text(None, "あ".chars().chain(ji.iter().copied()))?;
        let lacks = |f: &typeset::font::Family| ji.iter().filter(|c| !typeset::font::covers(f, std::iter::once(**c))).count();
        if lacks(other) < lacks(fam) {
            return Ok(other);
        }
    }
    Ok(fam)
}

/// PNG / JPEG の画素数 (幅, 高さ)。読めなければ None。
/// 中身は復号しない — 大きさを知るだけなら頭を見れば足りる。
pub fn image_px(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        // 署名8 + 長さ4 + "IHDR"4 の後に、幅・高さが BE で並ぶ
        let w = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let h = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        return Some((w, h));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                return None;
            }
            let marker = bytes[i + 1];
            // 単独の印(長さ無し)は飛ばす
            if marker == 0xFF || (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
                i += 2;
                continue;
            }
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            // SOF0〜3 に高さ・幅
            if matches!(marker, 0xC0..=0xC3) {
                let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
                return Some((w, h));
            }
            i += 2 + len;
        }
        return None;
    }
    None
}

/// `RRGGBB` の1成分を 0.0〜1.0 で返す。読めない色は黒として扱う。
/// (calc の「文字列 → gpui::Rgba」はこの上の包み — gpui はここに入れない)
pub fn hex(s: &str, i: usize) -> f32 {
    s.get(i * 2..i * 2 + 2)
        .and_then(|h| u8::from_str_radix(h, 16).ok())
        .map(|v| v as f32 / 255.0)
        .unwrap_or(0.0)
}

pub fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok())
        .collect()
}

/// 自分の名乗り(誰が開いているか)。user@host。
pub fn lock_identity() -> String {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "?".into());
    let host = std::fs::read_to_string("/etc/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "?".into());
    format!("{user}@{host}")
}

/// 排他ロックの置き場(LibreOffice と同じ `.~lock.<名前>#`)。
/// ファイルサーバーの共有フォルダで「同時に開いて後勝ちで潰す」を防ぐ。
pub fn lock_path_for(p: &std::path::Path) -> PathBuf {
    let name = p.file_name().unwrap_or_default().to_string_lossy();
    p.with_file_name(format!(".~lock.{name}#"))
}

/// 先客のロックを読む(あれば名乗りを返す)。自分自身のロックは先客と見ない。
/// fallback は名乗りの読めないロックの呼び名(「誰か」の訳 — 言葉はアプリの領分)
pub fn foreign_lock(p: &std::path::Path, fallback: &str) -> Option<String> {
    let lp = lock_path_for(p);
    let raw = std::fs::read_to_string(lp).ok()?;
    let who = raw
        .split(',')
        .map(str::trim)
        .find(|t| !t.is_empty())
        .unwrap_or(fallback)
        .to_string();
    (who != lock_identity()).then_some(who)
}

/// Where the signing key lives: `~/.config/aiseed-office/sign.key`, shared by
/// calc and writer (the 32-byte seed of the private key)
pub fn sign_key_path() -> PathBuf {
    pyrun::config_dir().join("sign.key")
}

/// Where the signature of a file lives: `name.xlsx.sig` / `name.docx.sig` beside it
pub fn sig_path_for(p: &std::path::Path) -> PathBuf {
    let mut os = p.as_os_str().to_owned();
    os.push(".sig");
    PathBuf::from(os)
}

/// 鍵が用意できなかった理由。**文言はここでは作らない**(RunErr と同じ型)
#[derive(Debug)]
pub enum KeyErr {
    /// 鍵ファイルが壊れている(~/.config/aiseed-office/sign.key)
    Corrupt,
    /// OS の乱数が取れない
    NoRandom(String),
    /// 鍵ファイルが置けない
    CantStore(std::io::Error),
}

/// 署名の鍵を読む。無ければ作る(OS の乱数を種にする)。
///
/// **どの機械でも同じ強さの鍵**を作る。種は `getrandom`(unix は
/// getrandom(2)/urandom、Windows は BCryptGenRandom)— 2026-08-17 に
/// calc/writer を Windows の的に足すまで、ここは `/dev/urandom` 直読みの
/// `#[cfg(unix)]` で、**Windows では calc も writer も組めなかった**。
/// 時刻や pid で代用しないのは、これが署名の鍵だから。
///
/// 置き方だけは的で違う: unix は 0600 で作る。Windows に mode は無く、
/// 置き場(利用者の profile の下)が既に本人だけの物なので `create_new` のみ。
pub fn load_or_make_key() -> Result<ed25519_dalek::SigningKey, KeyErr> {
    let kp = sign_key_path();
    if let Ok(bytes) = std::fs::read(&kp) {
        let seed: [u8; 32] = bytes
            .get(..32)
            .and_then(|b| b.try_into().ok())
            .ok_or(KeyErr::Corrupt)?;
        return Ok(ed25519_dalek::SigningKey::from_bytes(&seed));
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| KeyErr::NoRandom(e.to_string()))?;
    if let Some(dir) = kp.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    use std::io::Write as _;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        o.mode(0o600);
    }
    o.open(&kp)
        .and_then(|mut f| f.write_all(&seed))
        .map_err(KeyErr::CantStore)?;
    Ok(ed25519_dalek::SigningKey::from_bytes(&seed))
}

/// **自動復旧の控えの置き場。** `~/.config/aiseed-office/recover/`。
///
/// 本家(ローカルの Excel / Word)と同じ考え方で、**開いているファイルを
/// 勝手に上書きしない**。落ちたとき・電源が切れたときに失う分を減らす
/// ための別の控えで、無事に保存できたら消します。上書きしてしまうと
/// 「保存していないつもりの変更」が原本に入り、Ctrl+Z でも戻せません
/// — 帳票では取り返しがつきません。
///
/// **表と文章で同じ置き場です**(2026-08-21)。前は表にしか無く、
/// 道の作り方も表の中に閉じていました。文章にも要るので出しました。
pub fn recover_dir() -> PathBuf {
    pyrun::config_dir().join("recover")
}

/// いまの文書・ブックの控えの道。名前は**元の道から作る**ので、同じ
/// ファイルを開き直したときに同じ控えを指します。
///
/// `ext` は控えの拡張子です(表は `xlsx`、文章は `adoc`)。同じ場所に
/// 両方が並ぶので、種類は拡張子で見分けます。
pub fn recover_path_for(orig: Option<&std::path::Path>, ext: &str, untitled: &str) -> PathBuf {
    let key = match orig {
        Some(p) => {
            // 道をそのまま名前にはできないので、道の hash と見える名前
            let mut h: u64 = 1469598103934665603;
            for b in p.to_string_lossy().as_bytes() {
                h ^= *b as u64;
                h = h.wrapping_mul(1099511628211);
            }
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "doc".into());
            format!("{stem}-{h:016x}")
        }
        None => untitled.to_string(),
    };
    recover_dir().join(format!("{key}.{ext}"))
}

/// The formats a recovery copy of a document can have: the one the document is saved in (a
/// workbook's is `xlsx`)
pub const DOC_COPY_EXTS: [&str; 4] = ["adoc", "docx", "odt", "md"];

/// [`stale_recovers`] of the documents, in every format
pub fn stale_doc_recovers() -> Vec<(String, PathBuf)> {
    DOC_COPY_EXTS.iter().flat_map(|e| stale_recovers(e)).collect()
}

/// 無事に保存できたら控えは要りません(消し忘れると次の起動で
/// 「落ちた後です」と嘘を言います)
pub fn drop_recover(orig: Option<&std::path::Path>, ext: &str, untitled: &str) {
    let p = recover_path_for(orig, ext, untitled);
    remove_recover(&p);
}

/// Removes a recovery copy and the notes beside it.
pub fn remove_recover(copy: &std::path::Path) {
    let _ = std::fs::remove_file(copy);
    let _ = std::fs::remove_file(copy.with_extension("path"));
    let _ = std::fs::remove_file(copy.with_extension("damaged"));
}

/// 起動のときに残っている控え(前回落ちた跡)。`(見える名前, 控えの道)`。
///
/// `ext` で種類を絞ります — 表の画面に文章の控えを出しても開けません。
pub fn stale_recovers(ext: &str) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(recover_dir()) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some(ext) {
            continue;
        }
        let orig = std::fs::read_to_string(p.with_extension("path")).ok();
        let name = orig.unwrap_or_else(|| {
            p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
        });
        out.push((name, p));
    }
    out.sort();
    out
}

/// Writes a file that only this user may read (mode 0600 on Unix), creating its
/// parent folder if it is missing. The recovery copies hold the plain content,
/// even of password-protected documents, so they go through here. When the parent
/// is the recovery folder itself it is made 0700 as well; no other parent is
/// ever changed. On other systems this is a plain write.
pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
        #[cfg(unix)]
        if d == recover_dir() {
            use std::os::unix::fs::PermissionsExt as _;
            if std::fs::metadata(d)?.permissions().mode() & 0o077 != 0 {
                std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))?;
            }
        }
    }
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        // A file that already existed keeps its old mode in open(), so narrow it
        if f.metadata()?.permissions().mode() & 0o077 != 0 {
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(bytes)
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}

/// 控えの隣に「元はどのファイルか」を書き添えます。復旧のときに
/// 「どのファイルの控えか」を言うためです
pub fn note_recover_origin(record: &std::path::Path, orig: Option<&std::path::Path>) {
    if let Some(o) = orig {
        let _ = write_private(&record.with_extension("path"), o.to_string_lossy().as_bytes());
    }
}

/// What a `.sig` beside a file says about it. **No sentences are made here**
/// (same kind as [`KeyErr`]); the apps make the texts.
///
/// The signature detects that the content changed after it was signed. It does
/// not prove who signed: the name in the `.sig` is plain text that anyone can
/// write, and there is no list of trusted keys (decided 2026-12-17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SigState {
    /// No `.sig` beside the file
    Missing,
    /// The signature verifies and the key is this PC's key
    Mine,
    /// The signature verifies, but with another key. `name` is what the `.sig`
    /// says (not confirmed; control characters removed, length capped), `key`
    /// a short fingerprint of the public key (`xxxxxxxx-xxxxxxxx`)
    Other { name: String, key: String },
    /// A `.sig` exists but does not verify: the content changed after signing,
    /// or the `.sig` was edited or is damaged
    Mismatch,
}

/// Why signing or checking did not work. **No sentences are made here**
#[derive(Debug)]
pub enum SignErr {
    /// The file to sign or check cannot be read
    Read(std::io::Error),
    /// The `.sig` cannot be written
    Write(std::io::Error),
    /// The key cannot be prepared
    Key(KeyErr),
}

/// The longest signer name returned by [`check_signature`], in characters
const SIGNER_NAME_MAX: usize = 64;

/// A short fingerprint of a public key: the first 16 hex digits, in two groups
/// of 8 joined by a hyphen
pub fn key_fingerprint(pubkey: &[u8]) -> String {
    let h = to_hex(pubkey);
    let h = h.get(..16).unwrap_or(&h);
    match h.split_at_checked(8) {
        Some((a, b)) if !b.is_empty() => format!("{a}-{b}"),
        _ => h.to_string(),
    }
}

/// This PC's public key, only if the key file exists and is readable.
/// Never creates the key file (checking must not write anything).
fn own_public_key() -> Option<[u8; 32]> {
    let bytes = std::fs::read(sign_key_path()).ok()?;
    let seed: [u8; 32] = bytes.get(..32)?.try_into().ok()?;
    Some(*ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().as_bytes())
}

/// **Checks the `.sig` beside a file. Never writes anything** (no `.sig`, no
/// key file).
///
/// A signature that verifies with this PC's key is [`SigState::Mine`]. One that
/// verifies with the key written in the `.sig` itself, but not this PC's key, is
/// [`SigState::Other`]: it shows only that the content is the same as when
/// somebody signed it. A `.sig` that cannot be read or parsed is
/// [`SigState::Mismatch`], so that it never leads to a silent new signature.
/// The signer name is returned only for `Other`; it decides nothing.
///
/// The content of this function is here once (calc and writer used to keep the
/// same 40 lines each, 2026-08-21). The texts stay in the apps: the translation
/// scan (`ui/gen_i18n.py`) looks only at `calc/src`, `writer/src` and `ui/src`.
pub fn check_signature(path: &Path) -> Result<SigState, SignErr> {
    use ed25519_dalek::Verifier as _;
    let bytes = std::fs::read(path).map_err(SignErr::Read)?;
    let sp = sig_path_for(path);
    if std::fs::symlink_metadata(&sp).is_err() {
        return Ok(SigState::Missing);
    }
    let Ok(txt) = std::fs::read_to_string(&sp) else {
        return Ok(SigState::Mismatch);
    };
    let field = |k: &str| -> Option<String> {
        txt.lines().find(|l| l.starts_with(k)).map(|l| l[k.len()..].trim().to_string())
    };
    let parsed = (|| -> Option<(String, [u8; 32], bool)> {
        let signer = field("signer:")?;
        let vk: [u8; 32] = unhex(&field("pubkey:")?)?.try_into().ok()?;
        let sg: [u8; 64] = unhex(&field("sig:")?)?.try_into().ok()?;
        let key = ed25519_dalek::VerifyingKey::from_bytes(&vk).ok()?;
        let sig = ed25519_dalek::Signature::from_bytes(&sg);
        Some((signer, vk, key.verify(&bytes, &sig).is_ok()))
    })();
    let Some((signer, vk, true)) = parsed else {
        return Ok(SigState::Mismatch);
    };
    if own_public_key() == Some(vk) {
        return Ok(SigState::Mine);
    }
    // The name is shown on the status line: no control characters, and none of
    // the invisible characters that reorder or hide text
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    let name: String = signer.chars().filter(|c| !hidden(*c)).take(SIGNER_NAME_MAX).collect();
    Ok(SigState::Other { name, key: key_fingerprint(&vk) })
}

/// **Signs a file with this PC's key** and writes the `.sig` beside it,
/// replacing one that is already there. Returns the name of the `.sig` file.
///
/// The caller decides whether replacing is allowed (the apps ask the user to
/// press the button again before they replace a signature that is not this
/// PC's valid one).
pub fn sign(path: &Path) -> Result<String, SignErr> {
    use ed25519_dalek::Signer as _;
    let bytes = std::fs::read(path).map_err(SignErr::Read)?;
    let sp = sig_path_for(path);
    let key = load_or_make_key().map_err(SignErr::Key)?;
    let sig = key.sign(&bytes);
    let txt = format!(
        "office-sign v1\nsigner: {}\npubkey: {}\nsig: {}\n",
        lock_identity(),
        to_hex(key.verifying_key().as_bytes()),
        to_hex(&sig.to_bytes())
    );
    typeset::atomic::save(&sp, |mut f| {
        use std::io::Write as _;
        f.write_all(txt.as_bytes()).map_err(|e| e.to_string())
    })
    .map_err(|e| SignErr::Write(std::io::Error::other(e)))?;
    Ok(sp.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

/// 要求のシート(名前。省略はいまのシート)を添字に。
/// 名前の表を字の表にする(見出し, 中身)。見出しの行が無い表は `列1` `列2` … と呼ぶ
#[cfg(feature = "df")]
fn table_strings(h: &impl Host, name: &str) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let book = h.book();
    let (sh, t) = book
        .sheets
        .iter()
        .find_map(|s| s.tables.iter().find(|t| t.name == name).map(|t| (s, t)))
        .ok_or_else(|| format!("表「{name}」がありません(sheet_tables で名前を見てください)"))?;
    let cell = |r: u32, c: u32| match sh.value(book::Pos::new(r, c)) {
        book::Value::Number(n) => n.to_string(),
        book::Value::Empty => String::new(),
        // A moment with a zone goes marked, so that polars makes a Datetime
        // column of it (pivot::to_frame)
        book::Value::Zoned { unix, zone, .. } => format!("\u{1d}{unix}[{zone}]"),
        v => v.display(),
    };
    let mut rows: Vec<Vec<String>> = (t.a.row..=t.b.row)
        .map(|r| (t.a.col..=t.b.col).map(|c| cell(r, c)).collect())
        .collect();
    let head: Vec<String> = if t.header && !rows.is_empty() {
        rows.remove(0)
    } else {
        (1..=(t.b.col - t.a.col + 1)).map(|i| format!("列{i}")).collect()
    };
    Ok((head, rows))
}

#[cfg(feature = "df")]
fn table_verb(h: &impl Host, cmd: &str, o: &Jobj) -> String {
    let Some(name) = o.str("table") else { return err("table(表の名前)がありません") };
    let (head, body) = match table_strings(h, &name) {
        Ok(x) => x,
        Err(e) => return err(&e),
    };
    let grid = |rows: &[Vec<String>]| J::A(rows.iter().map(|r| J::A(r.iter().map(|c| J::S(c.clone())).collect())).collect()).to_json();
    match cmd {
        "table_schema" => match pivot::table::schema(&head, &body) {
            Ok(sc) => {
                let cols: Vec<J> = sc.cols.iter().map(|(n, t)| J::A(vec![J::S(n.clone()), J::S(t.to_string())])).collect();
                format!("{{\"ok\":true,\"rows\":{},\"cols\":{}}}", sc.rows, J::A(cols).to_json())
            }
            Err(e) => err(&e),
        },
        "table_head" => {
            let n = o.num("n").map(|x| x as usize).unwrap_or(5).clamp(1, 50);
            format!("{{\"ok\":true,\"rows\":{},\"values\":{}}}", body.len(), grid(&pivot::table::head(&head, &body, n)))
        }
        _ => {
            let Some(sql) = o.str("sql") else { return err("sql がありません") };
            let limit = o.num("limit").map(|x| x as usize).unwrap_or(200).clamp(1, 1000);
            match pivot::table::query(&name, &head, &body, &sql, limit) {
                Ok(a) => {
                    let mut rows = vec![a.cols.clone()];
                    rows.extend(a.rows);
                    format!("{{\"ok\":true,\"total\":{},\"values\":{}}}", a.total, grid(&rows))
                }
                Err(e) => err(&e),
            }
        }
    }
}

#[cfg(not(feature = "df"))]
fn table_verb(_h: &impl Host, _cmd: &str, _o: &Jobj) -> String {
    err("この組み方には表の道具(polars)が入っていません(ops の df の機能)")
}

fn sheet_index(h: &impl Host, o: &Jobj) -> Result<usize, String> {
    match o.str("sheet") {
        None => Ok(h.active()),
        Some(name) => h
            .book()
            .sheets
            .iter()
            .position(|s| s.name == name)
            .ok_or_else(|| err(&format!("シート「{name}」がありません"))),
    }
}

/// 要求の範囲(a1 は "B2" か "B2:D4")を (シート, 左上, 右下) に。
fn target(h: &impl Host, o: &Jobj) -> Result<(usize, book::Pos, book::Pos), String> {
    let si = sheet_index(h, o)?;
    let a1 = o.str("a1").ok_or_else(|| err("a1 がありません"))?;
    let mut it = a1.split(':');
    let a = it.next().and_then(book::Pos::parse).ok_or_else(|| err("a1 が読めません"))?;
    let b = match it.next() {
        Some(t) => book::Pos::parse(t).ok_or_else(|| err("a1 が読めません"))?,
        None => a,
    };
    Ok((si, a, b))
}

// ---- 受け口(AF_UNIX)の世話 ------------------------------------------------
//
// **ソケットを開いて行を積む所は、どのアプリでも同じ**なので1本にします
// (2026-08-19 発注者「calc が rpc に対応しているのであれば、writer でも
// 使えるようにして」)。捌くのはアプリの主スレッドの仕事なので、そちらは
// 各アプリに残します — gpui の型を持ち込まないためです。

/// 受け口に来た1要求。答えは `reply` へ返します。
pub struct Req {
    pub line: String,
    pub reply: std::sync::mpsc::Sender<String>,
    /// None: the request came from the app socket, where every command is allowed.
    /// Some: it came from the socket of one macro run, which may use only the
    /// commands of [`MACRO_VERBS`] on the book or document named by the scope.
    pub scope: Option<std::sync::Arc<Scope>>,
}

/// What a connection on a macro socket may do.
pub struct Scope {
    /// Identity of the book or document the macro was started from (see
    /// [`next_tab_id`]).
    pub tab: u64,
    /// The open folder. A macro the user pressed may save to a path inside it.
    /// None: no save to a path.
    pub folder: Option<PathBuf>,
}

/// The one queue of the process. The app socket and every macro socket push
/// their requests into it, and the main thread of the app drains it.
pub fn queue() -> Queue {
    static Q: std::sync::OnceLock<Queue> = std::sync::OnceLock::new();
    Q.get_or_init(Queue::default).clone()
}

/// A new identity for a book or document tab (a counter that starts at 1).
pub fn next_tab_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

/// The commands a macro may send on its own socket. Everything not listed is
/// refused (fail closed). Missing on purpose: `new`, `open`, `close`,
/// `press`, `option`, `ribbon`, `ui_state`,
/// `choose`, `drag` and `delete_picked`, which open files, drive the screen or
/// change settings.
pub const MACRO_VERBS: &[&str] = &[
    // book
    "ping", "book_info", "save", "get", "get_formula", "set", "expand", "calculate",
    "selection", "select", "activate_sheet", "status", "to_pdf", "print", "copy_sheet",
    "delete_sheet", "freeze", "sheet_visible", "table_schema", "table_head",
    "table_query", "sheet_tables", "table_style", "table_total", "table_to_range",
    "read_only_rec", "page_setup", "set_page_setup", "note", "hyperlink", "phonetic",
    "set_phonetic", "group",
    "array_info", "layout", "move_range", "autofit", "insert_rows", "delete_rows",
    "insert_cols", "delete_cols", "pictures", "add_image", "names", "define_name",
    "delete_name", "merges", "merge", "unmerge", "merge_area", "clear",
    "clear_contents", "get_fmt", "set_fmt", "clear_formats", "col_width",
    "row_height", "end",
    // document
    "text", "set_text", "fields", "merge_fields", "fill_field", "fill_one",
    "set_style", "adoc", "macro_begin", "macro_end", "export", "outline",
    "read_blocks", "replace_blocks", "format_blocks", "insert_blocks",
    "delete_blocks", "drawings", "edit_drawing", "drawing_boxes", "delete_drawing",
    "find", "fill_fields", "cursor_block",
    // the format of a document or a workbook
    "format", "set_format", "formats",
];

/// Decides whether a request from a macro socket may be handled. `Err` is the
/// complete JSON reply line.
pub fn macro_gate(scope: &Scope, line: &str) -> Result<(), String> {
    let Some(o) = Jobj::parse(line) else {
        return Err(err("the line is not JSON"));
    };
    let Some(cmd) = o.str("cmd") else {
        return Err(err("cmd is missing"));
    };
    if !MACRO_VERBS.contains(&cmd.as_str()) {
        return Err(err(&format!("this command is not available to a macro: {cmd}")));
    }
    // The file a command writes: `path` for save and to_pdf, `out` for export
    let key = match cmd.as_str() {
        "save" | "to_pdf" => "path",
        "export" => "out",
        _ => return Ok(()),
    };
    let Some(path) = o.str(key) else {
        // `save` without a path writes to the file the book already has
        return Ok(());
    };
    let Some(folder) = scope.folder.as_deref() else {
        return Err(err("this macro has no open folder to save into"));
    };
    let path = Path::new(&path);
    if !path.is_absolute() {
        return Err(err(
            "the path must be absolute; build it from the environment variable OFFICEWORK_BINDER",
        ));
    }
    let outside = || Err(err("a macro can save only inside the open folder"));
    let Ok(folder) = folder.canonicalize() else {
        return outside();
    };
    // Resolve links first, so that a link inside the folder that points outside
    // is refused. This also holds for a link whose target does not exist yet:
    // it fails to resolve and is refused, because a plain write would follow it.
    // A file that does not exist yet is judged by its parent.
    let resolved = if std::fs::symlink_metadata(path).is_ok() {
        path.canonicalize()
    } else {
        let name = path.file_name().filter(|_| {
            matches!(path.components().next_back(), Some(std::path::Component::Normal(_)))
        });
        match (path.parent(), name) {
            (Some(parent), Some(name)) => parent.canonicalize().map(|p| p.join(name)),
            _ => return outside(),
        }
    };
    match resolved {
        Ok(r) if r.starts_with(&folder) => Ok(()),
        _ => outside(),
    }
}

/// 溜まった要求。アプリの主スレッドが取り出して捌きます。
pub type Queue = std::sync::Arc<std::sync::Mutex<Vec<Req>>>;

/// **すでに動いている本体に話しかける**(2026-08-20)。
///
/// 返事の1行を返します。誰も居なければ `None` です。
///
/// # なぜ要るか — ファイルの関連付け
///
/// 統合してからは「タブ1つ = ファイル1つ」です。ファイルの管理画面で
/// 2枚目を開いたときに**窓がもう1つ立つ**と、その形が崩れます。
/// 開いている本体に渡して、タブとして開くのが正しい姿です。
///
/// 待つのは 500 ミリ秒までです。相手が居るのに黙っている(固まっている)
/// ときに、こちらまで止まらないためです。
#[cfg(unix)]
pub fn ask(app: &str, line: &str) -> Option<String> {
    use std::io::{BufRead as _, Write as _};
    let path = sock_path(app);
    if is_fallback_sock(&path) {
        // Do not talk to a socket in a folder that is not ours
        sock_dir_is_private(path.parent()?).ok()?;
    }
    let mut c = std::os::unix::net::UnixStream::connect(path).ok()?;
    let wait_for = Some(std::time::Duration::from_millis(500));
    let _ = c.set_read_timeout(wait_for);
    let _ = c.set_write_timeout(wait_for);
    c.write_all(line.as_bytes()).ok()?;
    c.write_all(b"\n").ok()?;
    c.flush().ok()?;
    let mut reply = String::new();
    std::io::BufReader::new(c).read_line(&mut reply).ok()?;
    let reply = reply.trim().to_string();
    if reply.is_empty() {
        return None;
    }
    Some(reply)
}

/// **受け口を開く。** 開けたら真。
///
/// 開けなくてもアプリは動きます(黙らず標準エラーにだけ言います)。
/// `app` は名乗りで、`$XDG_RUNTIME_DIR/aiseed-office/<app>.sock` になります。
///
/// **Windows では作りません(2026-08-20 発注者)。** `#[cfg(unix)]` は
/// 移植待ちではなく決めです — 聞き続ける物を、使い道を決めないまま
/// 増やしません。
#[cfg(unix)]
pub fn listen(app: &'static str, queue: Queue) -> bool {
    let path = sock_path(app);
    if let Some(dir) = path.parent() {
        if is_fallback_sock(&path) {
            // The name is predictable, so the folder must be ours and private:
            // create it with mode 0700 and check what is there afterwards
            use std::os::unix::fs::DirBuilderExt as _;
            let _ = std::fs::DirBuilder::new().mode(0o700).create(dir);
            if let Err(e) = sock_dir_is_private(dir) {
                eprintln!("aiseed-office の受け口が開けません({app}): フォルダー {} は使えません({e})", dir.display());
                return false;
            }
        } else {
            let _ = std::fs::create_dir_all(dir);
        }
    }
    // **動いている本体の受け口を取り上げません**(2026-08-20 に見つけた)。
    // 前は残骸かどうかを見ずに消していたので、2つ目を起こすと1つ目の
    // 受け口が黙って自分に移り、道具の話し相手が入れ替わっていました。
    // *話しかけてみて、返事があれば生きている*ので、そのままにします
    if path.exists() {
        if ask(app, "{\"cmd\":\"ping\"}").is_some() {
            eprintln!("aiseed-office はすでに動いています({app})。受け口はそのままにします");
            return false;
        }
        let _ = std::fs::remove_file(&path); // 返事が無い = 前回の残骸
    }
    let listener = match std::os::unix::net::UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("aiseed-office の受け口が開けません({app}): {e}");
            return false;
        }
    };
    std::thread::spawn(move || {
        let open = std::sync::Arc::new(());
        for conn in listener.incoming() {
            let Ok(conn) = conn else { continue };
            serve_connection(conn, queue.clone(), app, None, None, &open);
        }
    });
    true
}

/// The longest request that is read: far more than the values of a large table need
#[cfg(unix)]
const LONGEST_LINE: u64 = 256 << 20;

/// How many connections one socket serves at a time
#[cfg(unix)]
const MOST_CONNECTIONS: usize = 128;

/// Serves one connection on its own thread: every line becomes a [`Req`] in the
/// queue, and the answer of the main thread goes back to the client. The app
/// socket and the macro sockets share this function.
#[cfg(unix)]
fn serve_connection(
    conn: std::os::unix::net::UnixStream,
    queue: Queue,
    app: &'static str,
    scope: Option<std::sync::Arc<Scope>>,
    stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    open: &std::sync::Arc<()>,
) {
    use std::io::{BufRead as _, Read as _, Write as _};
    // Each connection holds one count of `open` until its thread ends
    if std::sync::Arc::strong_count(open) > MOST_CONNECTIONS {
        return;
    }
    let held = open.clone();
    std::thread::spawn(move || {
        let _held = held;
        let Ok(mut w) = conn.try_clone() else { return };
        let mut r = std::io::BufReader::new(conn);
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            match r.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut bytes) {
                Ok(n) if n > 0 => {}
                _ => break,
            }
            if bytes.len() as u64 == LONGEST_LINE {
                let _ = w.write_all(b"{\"err\":\"the request is too long\"}\n");
                break;
            }
            let Ok(line) = std::str::from_utf8(&bytes) else { break };
            let line = line.trim_end_matches(['\n', '\r']).to_string();
            if line.trim().is_empty() {
                continue;
            }
            // The socket of a macro run is over: a process that outlived the
            // run gets no more answers on a connection it still holds
            if stop.as_ref().is_some_and(|s| s.load(std::sync::atomic::Ordering::Relaxed)) {
                break;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            queue.lock().expect("socket queue lock").push(Req { line, reply: tx, scope: scope.clone() });
            // Wait for the main thread to handle it (give up after 5 seconds)
            let resp = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or_else(|_| {
                format!("{{\"err\":\"{app} does not answer (busy, or closing)\"}}")
            });
            if w.write_all(resp.as_bytes()).is_err() {
                break;
            }
            let _ = w.write_all(b"\n");
        }
    });
}

/// The socket of one macro run. Its connections may only use the commands of
/// [`MACRO_VERBS`] on the book or document of the [`Scope`].
///
/// The socket lies in its own short folder (`pyrun::cage_work_dir("s")`, mode
/// 0700) and not in the work folder of the macro, because an AF_UNIX path may
/// be at most 104 bytes on macOS and the work folder names are too long under
/// the TMPDIR of the Mac. Show [`MacroSock::dir`] to the sandbox as writable and
/// give the path in the environment variable `OFFICEWORK_SOCK`. Dropping the
/// value stops the listener and removes the folder.
#[cfg(unix)]
pub struct MacroSock {
    dir: PathBuf,
    path: PathBuf,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(unix)]
impl MacroSock {
    pub fn open(scope: Scope) -> Result<MacroSock, String> {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        use std::sync::atomic::Ordering;
        let dir = pyrun::cage_work_dir("s");
        let path = dir.join("s");
        if path.as_os_str().len() > 100 {
            return Err("the path of the macro socket is too long".into());
        }
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|e| e.to_string())?;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        let listener = match std::os::unix::net::UnixListener::bind(&path) {
            Ok(l) => l,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(e.to_string());
            }
        };
        if let Err(e) = listener.set_nonblocking(true) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e.to_string());
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let scope = std::sync::Arc::new(scope);
        let flag = stop.clone();
        std::thread::spawn(move || {
            let open = std::sync::Arc::new(());
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((conn, _)) => {
                        let _ = conn.set_nonblocking(false);
                        serve_connection(conn, queue(), "aiseed-office", Some(scope.clone()), Some(flag.clone()), &open);
                    }
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
                }
            }
        });
        Ok(MacroSock { dir, path, stop })
    }

    /// The socket.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The folder to show to the sandbox as writable.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

#[cfg(unix)]
impl Drop for MacroSock {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Where there is no unix socket, a macro has no socket at all: `open` always
/// fails and the macro runs without one.
#[cfg(not(unix))]
pub struct MacroSock {
    dir: PathBuf,
}

#[cfg(not(unix))]
impl MacroSock {
    pub fn open(_scope: Scope) -> Result<MacroSock, String> {
        Err("a macro socket needs a unix system".into())
    }
    pub fn path(&self) -> &Path {
        &self.dir
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// **`HOME` を触る試験を直列に回すための錠**(2026-08-21)。
///
/// 鍵の置き場も控えの置き場も `HOME` の下です。同時に走ると別の試験が
/// 立てた `HOME` を見て落ちます(実際に落ちました)。毒された錠は中身を
/// 取り出して使います — 1本落ちたせいで残りが「錠が毒された」で落ちると、
/// 本当の原因が見えなくなります。
#[cfg(test)]
static HOME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
fn own_home() -> std::sync::MutexGuard<'static, ()> {
    HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod sign_tests {
    use super::*;

    /// Runs `body` with a fresh HOME (the key lives under it), so that the
    /// real `~/.config` is never touched
    fn with_home(tag: &str, body: impl FnOnce(&Path)) {
        let _home = own_home();
        let home = std::env::temp_dir().join(format!("ops-sign-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let from = std::env::var_os("HOME");
        unsafe { std::env::set_var("HOME", &home) };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(&home)));
        match from {
            Some(v) => unsafe { std::env::set_var("HOME", v) },
            None => unsafe { std::env::remove_var("HOME") },
        }
        let _ = std::fs::remove_dir_all(&home);
        if let Err(e) = r {
            std::panic::resume_unwind(e);
        }
    }

    fn doc(home: &Path) -> PathBuf {
        let f = home.join("report.adoc");
        std::fs::write(&f, "= Report\n\nBody.\n").unwrap();
        f
    }

    /// A `.sig` signed with a freshly made key, with a free `signer:` line
    fn forged_sig(f: &Path, signer: &str) -> String {
        use ed25519_dalek::Signer as _;
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).unwrap();
        let key = ed25519_dalek::SigningKey::from_bytes(&seed);
        let sig = key.sign(&std::fs::read(f).unwrap());
        let pk = to_hex(key.verifying_key().as_bytes());
        std::fs::write(
            sig_path_for(f),
            format!("office-sign v1\nsigner: {signer}\npubkey: {pk}\nsig: {}\n", to_hex(&sig.to_bytes())),
        )
        .unwrap();
        key_fingerprint(key.verifying_key().as_bytes())
    }

    #[test]
    fn sign_then_check_is_mine_and_writes_nothing() {
        with_home("mine", |home| {
            let f = doc(home);
            assert_eq!(check_signature(&f).unwrap(), SigState::Missing);
            assert!(!sig_path_for(&f).exists(), "checking must not create a .sig");
            let name = sign(&f).unwrap();
            assert!(name.ends_with(".sig"), "{name}");
            let before = std::fs::read(sig_path_for(&f)).unwrap();
            assert_eq!(check_signature(&f).unwrap(), SigState::Mine);
            assert_eq!(std::fs::read(sig_path_for(&f)).unwrap(), before);
        });
    }

    #[test]
    fn changed_content_is_a_mismatch_and_is_not_signed_again() {
        with_home("mismatch", |home| {
            let f = doc(home);
            sign(&f).unwrap();
            std::fs::write(&f, "= Report\n\nChanged.\n").unwrap();
            let before = std::fs::read(sig_path_for(&f)).unwrap();
            assert_eq!(check_signature(&f).unwrap(), SigState::Mismatch);
            assert_eq!(check_signature(&f).unwrap(), SigState::Mismatch);
            assert_eq!(std::fs::read(sig_path_for(&f)).unwrap(), before, "no silent re-sign");
        });
    }

    #[test]
    fn a_signature_made_with_another_key_is_other_never_mine() {
        with_home("forged", |home| {
            let f = doc(home);
            sign(&f).unwrap();
            std::fs::write(&f, "= Report\n\nForged.\n").unwrap();
            let fp = forged_sig(&f, "someone@elsewhere");
            let before = std::fs::read(sig_path_for(&f)).unwrap();
            match check_signature(&f).unwrap() {
                SigState::Other { name, key } => {
                    assert_eq!(name, "someone@elsewhere");
                    assert_eq!(key, fp);
                    assert_eq!(key.len(), 17);
                }
                other => panic!("expected Other: {other:?}"),
            }
            assert_eq!(std::fs::read(sig_path_for(&f)).unwrap(), before);
        });
    }

    #[test]
    fn with_no_key_file_a_valid_signature_is_other_and_no_key_is_made() {
        with_home("nokey", |home| {
            let f = doc(home);
            forged_sig(&f, "someone@elsewhere");
            assert!(!sign_key_path().exists());
            assert!(matches!(check_signature(&f).unwrap(), SigState::Other { .. }));
            assert!(!sign_key_path().exists(), "checking must not create sign.key");
            // A damaged key file counts as no key
            std::fs::create_dir_all(sign_key_path().parent().unwrap()).unwrap();
            std::fs::write(sign_key_path(), b"short").unwrap();
            assert!(matches!(check_signature(&f).unwrap(), SigState::Other { .. }));
            assert_eq!(std::fs::read(sign_key_path()).unwrap(), b"short");
        });
    }

    /// The `signer:` line decides nothing: editing it does not change a valid
    /// signature of this PC, and the name is never returned for `Mine`
    #[test]
    fn editing_the_signer_line_of_my_own_signature_still_gives_mine() {
        with_home("signer", |home| {
            let f = doc(home);
            sign(&f).unwrap();
            let sp = sig_path_for(&f);
            let txt = std::fs::read_to_string(&sp).unwrap();
            let edited: Vec<String> = txt
                .lines()
                .map(|l| if l.starts_with("signer:") { "signer: boss@company".into() } else { l.to_string() })
                .collect();
            std::fs::write(&sp, edited.join("\n") + "\n").unwrap();
            assert_eq!(check_signature(&f).unwrap(), SigState::Mine);
        });
    }

    #[test]
    fn damaged_sig_files_are_mismatches() {
        with_home("damaged", |home| {
            let f = doc(home);
            let sp = sig_path_for(&f);
            let good = {
                sign(&f).unwrap();
                std::fs::read_to_string(&sp).unwrap()
            };
            let pk_line = good.lines().find(|l| l.starts_with("pubkey:")).unwrap().to_string();
            let sg_line = good.lines().find(|l| l.starts_with("sig:")).unwrap().to_string();
            let cases: Vec<Vec<u8>> = vec![
                b"garbage\n".to_vec(),
                vec![0xff, 0xfe, 0x00, 0x80],
                good.replace(&pk_line, "pubkey: abcd").into_bytes(),
                good.replace(&pk_line, &format!("pubkey: {}", "zz".repeat(32))).into_bytes(),
                good.replace(&sg_line, "sig: 00").into_bytes(),
                good.replace(&sg_line, &format!("sig: {}", "zz".repeat(64))).into_bytes(),
                Vec::new(),
            ];
            for c in cases {
                std::fs::write(&sp, &c).unwrap();
                assert_eq!(check_signature(&f).unwrap(), SigState::Mismatch, "{:?}", String::from_utf8_lossy(&c));
                assert_eq!(std::fs::read(&sp).unwrap(), c, "checking must not write");
            }
        });
    }

    #[test]
    fn the_name_of_the_signer_is_cleaned() {
        with_home("name", |home| {
            let f = doc(home);
            forged_sig(&f, &format!("a\u{1b}[31mb\u{7}{}", "x".repeat(300)));
            match check_signature(&f).unwrap() {
                SigState::Other { name, .. } => {
                    assert!(name.chars().all(|c| !c.is_control()), "{name:?}");
                    assert_eq!(name.chars().count(), 64);
                    assert!(name.starts_with("a[31mb"));
                }
                other => panic!("expected Other: {other:?}"),
            }
        });
    }

    #[test]
    fn a_missing_file_cannot_be_read() {
        with_home("read", |home| {
            assert!(matches!(check_signature(&home.join("none.adoc")), Err(SignErr::Read(_))));
            assert!(matches!(sign(&home.join("none.adoc")), Err(SignErr::Read(_))));
        });
    }

    #[test]
    fn signing_over_another_signature_replaces_it() {
        with_home("replace", |home| {
            let f = doc(home);
            forged_sig(&f, "someone@elsewhere");
            assert!(matches!(check_signature(&f).unwrap(), SigState::Other { .. }));
            sign(&f).unwrap();
            assert_eq!(check_signature(&f).unwrap(), SigState::Mine);
            // Over a mismatch too
            std::fs::write(&f, "= Report\n\nAgain.\n").unwrap();
            assert_eq!(check_signature(&f).unwrap(), SigState::Mismatch);
            sign(&f).unwrap();
            assert_eq!(check_signature(&f).unwrap(), SigState::Mine);
        });
    }
}

#[cfg(all(test, unix))]
mod sock_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn sock_dir_check_wants_our_private_real_folder() {
        let base = pyrun::private_tmp().join(format!("ops-sockdir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let d = base.join("aiseed-office-1");
        std::fs::create_dir(&d).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(sock_dir_is_private(&d).is_ok());
        // Readable by others but never writable: narrowed and used
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(sock_dir_is_private(&d).is_ok());
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
        // Writable by others: refused
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(sock_dir_is_private(&d).is_err());
        // A link to a good folder is refused too
        let good = base.join("good");
        std::fs::create_dir(&good).unwrap();
        std::fs::set_permissions(&good, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link = base.join("link");
        std::os::unix::fs::symlink(&good, &link).unwrap();
        assert!(sock_dir_is_private(&link).is_err());
        assert!(is_fallback_sock(&d.join("writer.sock")));
        assert!(!is_fallback_sock(&base.join("aiseed-office").join("writer.sock")));
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod recover_tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn write_private_narrows_a_wide_file_to_0600() {
        use std::os::unix::fs::PermissionsExt as _;
        let d = pyrun::private_tmp().join(format!("ops-wp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("copy.xlsx");
        std::fs::write(&f, "old old old").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&f, b"new").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"new");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        // A new file in a missing folder is made too
        let g = d.join("sub").join("n.path");
        write_private(&g, b"x").unwrap();
        assert_eq!(std::fs::metadata(&g).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// **控えの道は元のファイルごとに決まる。** 同じファイルを開き直したら
    /// 同じ控えを指し、別のファイルなら別の控えになります。
    ///
    /// 種類は拡張子で見分けます — 同じ置き場に表と文章の控えが並ぶので、
    /// 混ざると表の画面に文書の控えが出て、開けません。
    #[test]
    fn backup_path_and_listing() {
        let _home = own_home();
        let home = std::env::temp_dir().join(format!("ops-rec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let from = std::env::var_os("HOME");
        unsafe { std::env::set_var("HOME", &home) };

        let a = std::path::Path::new("/tmp/報告書.adoc");
        let b = std::path::Path::new("/tmp/別の報告書.adoc");
        assert_eq!(recover_path_for(Some(a), "adoc", "無題"), recover_path_for(Some(a), "adoc", "無題"));
        assert_ne!(recover_path_for(Some(a), "adoc", "無題"), recover_path_for(Some(b), "adoc", "無題"));
        // 名前の無い文書は決まった名前(開き直しても同じ控えを指す)
        assert!(recover_path_for(None, "adoc", "未保存の文書")
            .to_string_lossy()
            .contains("未保存の文書"));

        // 控えを2つ置く(文章と表を1つずつ)
        let sentence = recover_path_for(Some(a), "adoc", "無題");
        std::fs::create_dir_all(sentence.parent().unwrap()).unwrap();
        std::fs::write(&sentence, "= 報告書\n").unwrap();
        note_recover_origin(&sentence, Some(a));
        let table = recover_path_for(Some(a), "xlsx", "無題");
        std::fs::write(&table, b"PK").unwrap();

        // **拡張子で分かれる**(表の画面に文書の控えを出さない)
        let sentences = stale_recovers("adoc");
        assert_eq!(sentences.len(), 1, "{sentences:?}");
        assert_eq!(sentences[0].0, a.to_string_lossy(), "元の道を添えて見せる");
        assert_eq!(stale_recovers("xlsx").len(), 1);

        // 保存できたら消す。**添え書きも消える**(消し忘れると次の起動で
        // 「落ちた後です」と嘘を言う)
        drop_recover(Some(a), "adoc", "無題");
        assert!(!sentence.exists(), "控えが残っている");
        assert!(!sentence.with_extension("path").exists(), "添え書きが残っている");
        assert_eq!(stale_recovers("adoc").len(), 0);
        assert_eq!(stale_recovers("xlsx").len(), 1, "表の控えは消さない");

        match from {
            Some(v) => unsafe { std::env::set_var("HOME", v) },
            None => unsafe { std::env::remove_var("HOME") },
        }
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[cfg(all(test, feature = "df"))]
mod df_tests {
    use super::*;

    struct TestHost {
        book: book::Book,
    }
    impl Host for TestHost {
        fn app(&self) -> &'static str {
            "test"
        }
        fn book(&self) -> &book::Book {
            &self.book
        }
        fn book_mut(&mut self) -> &mut book::Book {
            &mut self.book
        }
        fn active(&self) -> usize {
            0
        }
        fn path(&self) -> Option<&std::path::Path> {
            None
        }
    }

    fn host() -> TestHost {
        let mut b = book::Book::new();
        let s = &mut b.sheets[0];
        for (a1, v) in [
            ("A1", "品名"), ("B1", "金額"),
            ("A2", "鉛筆"), ("B2", "100"),
            ("A3", "ノート"), ("B3", "250"),
            ("A4", "鉛筆"), ("B4", "300"),
        ] {
            s.set(book::Pos::parse(a1).unwrap(), book::Cell::input(v));
        }
        s.tables.push(book::TableDef {
            name: "売上".into(),
            a: book::Pos::new(0, 0),
            b: book::Pos::new(3, 1),
            header: true,
            ..Default::default()
        });
        TestHost { book: b }
    }

    #[test]
    fn the_table_verbs_read_schema_head_and_sql() {
        let mut h = host();
        let r = handle(&mut h, r#"{"cmd":"table_schema","table":"売上"}"#);
        assert!(r.contains("\"rows\":3") && r.contains("[\"金額\",\"number\"]"), "{r}");
        let r = handle(&mut h, r#"{"cmd":"table_head","table":"売上","n":1}"#);
        assert!(r.contains("[[\"品名\",\"金額\"],[\"鉛筆\",\"100\"]]"), "{r}");
        let r = handle(&mut h, r#"{"cmd":"table_query","table":"売上","sql":"SELECT 品名, SUM(金額) AS 計 FROM 売上 GROUP BY 品名 ORDER BY 計 DESC"}"#);
        assert!(r.contains("\"total\":2") && r.contains("[\"鉛筆\",\"400\"]"), "{r}");
        let r = handle(&mut h, r#"{"cmd":"table_query","table":"無い","sql":"SELECT 1"}"#);
        assert!(r.contains("がありません"), "{r}");
    }
}

#[cfg(all(test, unix))]
mod macro_sock_tests {
    use super::*;
    use std::io::{BufRead as _, Write as _};

    /// The tests that drain the one process-wide queue run one at a time
    static QUEUE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn scope(folder: Option<&Path>) -> Scope {
        Scope { tab: 7, folder: folder.map(|p| p.to_path_buf()) }
    }

    fn temp_folder(tag: &str) -> PathBuf {
        let d = pyrun::cage_work_dir(tag);
        std::fs::create_dir_all(&d).unwrap();
        d.canonicalize().unwrap()
    }

    #[test]
    fn macro_gate_allows_listed_verbs_only() {
        let s = scope(None);
        assert!(macro_gate(&s, r#"{"cmd":"get","a1":"A1"}"#).is_ok());
        assert!(macro_gate(&s, r#"{"cmd":"set","a1":"A1","value":"1"}"#).is_ok());
        // What the macro manual gives a document and a workbook
        for c in ["cursor_block", "format", "set_format", "formats"] {
            assert!(macro_gate(&s, &format!("{{\"cmd\":\"{c}\"}}")).is_ok(), "{c}");
        }
        for c in ["open", "press", "option", "new", "close", "ribbon", "bogus"] {
            let r = macro_gate(&s, &format!("{{\"cmd\":\"{c}\"}}")).unwrap_err();
            assert!(r.contains("not available to a macro"), "{c}: {r}");
        }
        assert!(macro_gate(&s, "not json").unwrap_err().contains("\"err\""));
        assert!(macro_gate(&s, r#"{"a":1}"#).unwrap_err().contains("\"err\""));
    }

    #[test]
    #[cfg(unix)]
    fn macro_gate_keeps_saves_inside_the_folder() {
        let dir = temp_folder("g");
        let other = temp_folder("o");
        std::fs::write(dir.join("old.ods"), b"x").unwrap();
        std::fs::write(other.join("secret.ods"), b"x").unwrap();
        std::os::unix::fs::symlink(&other, dir.join("link")).unwrap();
        let s = scope(Some(&dir));
        let save = |p: &str| macro_gate(&s, &format!("{{\"cmd\":\"save\",\"path\":\"{p}\"}}"));
        assert!(save(&format!("{}/new.ods", dir.display())).is_ok());
        assert!(save(&format!("{}/old.ods", dir.display())).is_ok());
        assert!(save(&format!("{}/secret.ods", other.display())).is_err());
        assert!(save(&format!("{}/../x.ods", dir.display())).is_err());
        assert!(save(&format!("{}/link/secret.ods", dir.display())).is_err());
        assert!(save(&format!("{}/link/new.ods", dir.display())).is_err());
        assert!(save(&format!("{}/missing/new.ods", dir.display())).is_err());
        assert!(save(&format!("{}/..", dir.display())).is_err());
        // A link whose target does not exist yet is refused too: a plain write
        // would follow it and make the file outside
        std::os::unix::fs::symlink(other.join("not-yet.ods"), dir.join("dangling.ods")).unwrap();
        assert!(save(&format!("{}/dangling.ods", dir.display())).is_err());
        let r = save("rel.ods").unwrap_err();
        assert!(r.contains("OFFICEWORK_BINDER"), "{r}");
        let none = scope(None);
        let r = macro_gate(&none, r#"{"cmd":"save","path":"/tmp/a.ods"}"#);
        assert!(r.is_err());
        // save without a path writes to the file the book already has
        assert!(macro_gate(&none, r#"{"cmd":"save"}"#).is_ok());
        // export uses `out`, to_pdf uses `path`
        let ex = |o: &str| macro_gate(&s, &format!("{{\"cmd\":\"export\",\"out\":\"{o}\"}}"));
        assert!(ex(&format!("{}/a.pdf", dir.display())).is_ok());
        assert!(ex(&format!("{}/a.pdf", other.display())).is_err());
        let r = macro_gate(&s, &format!("{{\"cmd\":\"to_pdf\",\"path\":\"{}/a.pdf\"}}", other.display()));
        assert!(r.is_err());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    #[cfg(unix)]
    fn macro_sock_carries_its_scope_and_goes_away() {
        let _g = QUEUE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        queue().lock().unwrap().clear();
        let sock = MacroSock::open(scope(None)).expect("open");
        let (path, dir) = (sock.path().to_path_buf(), sock.dir().to_path_buf());
        assert!(path.starts_with(&dir) && path.exists());
        let mut c = std::os::unix::net::UnixStream::connect(&path).unwrap();
        c.write_all(b"{\"cmd\":\"ping\"}\n").unwrap();
        let req = loop {
            if let Some(r) = queue().lock().unwrap().pop() {
                break r;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let sc = req.scope.as_ref().expect("scope");
        assert!(sc.tab == 7 && sc.folder.is_none());
        assert_eq!(req.line, "{\"cmd\":\"ping\"}");
        req.reply.send("{\"ok\":true}".into()).unwrap();
        let mut reply = String::new();
        std::io::BufReader::new(c).read_line(&mut reply).unwrap();
        assert_eq!(reply.trim(), "{\"ok\":true}");
        // A connection that is still open gets no answer once the run is over
        let mut held = std::os::unix::net::UnixStream::connect(&path).unwrap();
        drop(sock);
        assert!(!path.exists() && !dir.exists());
        // The other end may be closed already, and then the write itself fails (EPIPE)
        let _ = held.write_all(b"{\"cmd\":\"ping\"}\n");
        let mut late = String::new();
        let n = std::io::BufReader::new(held).read_line(&mut late).unwrap_or(0);
        assert_eq!(n, 0, "a request after the end of the run was answered: {late}");
        assert!(queue().lock().unwrap().is_empty());
    }

    /// A socket serves a limited number of connections, and one that ended makes room again
    #[cfg(unix)]
    #[test]
    fn a_socket_serves_a_limited_number_of_connections() {
        let open = std::sync::Arc::new(());
        let own: Queue = Default::default();
        let connect = || {
            let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
            serve_connection(b, own.clone(), "test", None, None, &open);
            a
        };
        let mut held: Vec<_> = (0..MOST_CONNECTIONS).map(|_| connect()).collect();
        let mut over = connect();
        assert_eq!(std::io::Read::read(&mut over, &mut [0u8; 1]).unwrap(), 0, "closed at once");
        held.clear();
        let t = std::time::Instant::now();
        while std::sync::Arc::strong_count(&open) > 1 {
            assert!(t.elapsed().as_secs() < 20, "the threads did not end");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// `table_query` is on the allow-list and runs SQL. The SQL functions that
    /// read a file (`read_csv` and the like) must stay out of the build: with
    /// them a macro could read any file the app can read.
    #[cfg(feature = "df")]
    #[test]
    fn macro_table_query_cannot_read_a_file() {
        let head = vec!["a".to_string()];
        let body = vec![vec!["1".to_string()]];
        assert!(pivot::table::query("t", &head, &body, "SELECT a FROM t", 10).is_ok());
        for f in ["read_csv", "read_parquet", "read_ipc", "read_json"] {
            let sql = format!("SELECT * FROM {f}('/etc/hostname')");
            assert!(pivot::table::query("t", &head, &body, &sql, 10).is_err(), "{f} is available");
        }
    }
}

#[cfg(test)]
mod phonetic_tests {
    use super::*;

    struct TestHost {
        book: book::Book,
    }
    impl Host for TestHost {
        fn app(&self) -> &'static str {
            "test"
        }
        fn book(&self) -> &book::Book {
            &self.book
        }
        fn book_mut(&mut self) -> &mut book::Book {
            &mut self.book
        }
        fn active(&self) -> usize {
            0
        }
        fn path(&self) -> Option<&std::path::Path> {
            None
        }
    }

    fn host() -> TestHost {
        let mut b = book::Book::new();
        let s = &mut b.sheets[0];
        s.set(book::Pos::parse("A1").unwrap(), book::Cell::input("斎藤"));
        s.set(book::Pos::parse("A2").unwrap(), book::Cell::input("田中"));
        s.set(book::Pos::parse("A3").unwrap(), book::Cell::input("42"));
        TestHost { book: b }
    }

    #[test]
    fn a_macro_reads_and_changes_the_phonetic_guide_of_a_range() {
        let mut h = host();
        let r = handle(&mut h, r#"{"cmd":"phonetic","a1":"A1:A3"}"#);
        assert!(r.contains(r#""cells":[[["#), "{r}");
        assert!(r.contains("null"), "a number has no guide: {r}");
        // A reading for the cells, cell by cell
        let r = handle(&mut h, r#"{"cmd":"phonetic","a1":"A1:A2","readings":[["サイトウ"],["タナカ"]]}"#);
        assert!(r.contains(r#""changed":2"#), "{r}");
        let r = handle(&mut h, r#"{"cmd":"phonetic","a1":"A1:A3","visible":true,"kind":"hiragana","font_size":8}"#);
        assert!(r.contains(r#""changed":2"#), "{r}");
        let sh = &h.book.sheets[0];
        let st = sh.phonetic_state(book::Pos::new(0, 0)).unwrap();
        assert_eq!(st.reading.as_deref(), Some("サイトウ"));
        assert!(st.visible);
        assert_eq!(st.look.kind, book::PhoneticType::Hiragana);
        assert_eq!(st.look.font.unwrap().size_pt, Some(8.0));
        // The row grew by the guide (8pt x 1.69)
        let base = sh.default_row_height.unwrap_or(book::DEFAULT_ROW_PT);
        assert!((sh.row_height[&0] - (base + 8.0 * book::GUIDE_LINE)).abs() < 0.01);
        // Reading back gives the state of the cells
        let r = handle(&mut h, r#"{"cmd":"phonetic","a1":"A1"}"#);
        assert!(r.contains(r#"[["サイトウ",true,"hiragana","left","#), "{r}");
        // Hiding gives the height back
        handle(&mut h, r#"{"cmd":"phonetic","a1":"A1:A2","visible":false}"#);
        assert!(h.book.sheets[0].row_height.is_empty());
    }

    #[test]
    fn a_macro_cannot_show_a_guide_that_has_no_reading_or_name_a_wrong_kind() {
        let mut h = host();
        let r = handle(&mut h, r#"{"cmd":"phonetic","a1":"A1","visible":true}"#);
        assert!(r.contains("err"), "{r}");
        let r = handle(&mut h, r#"{"cmd":"phonetic","a1":"A3","reading":"ヨン"}"#);
        assert!(r.contains("err"), "a number takes no reading: {r}");
        let r = handle(&mut h, r#"{"cmd":"phonetic","a1":"A1","kind":"kanji"}"#);
        assert!(r.contains("err"), "{r}");
    }

    #[test]
    fn the_macro_verbs_include_the_phonetic_ones() {
        assert!(MACRO_VERBS.contains(&"phonetic") && MACRO_VERBS.contains(&"set_phonetic"));
    }
}
