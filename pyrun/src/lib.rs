//! Python 実行の機構 — **calc と writer が共に使う**(DESIGN「操作の言葉を
//! 1本に」段A。2026-08-12 に calc/src/py.rs と ui::pyedit から純移動)。
//!
//! ここにあるのは「どう走らせるか」だけ: サンドボックス(Cage)・時間制限・
//! python の探索・plugins の走査・裏方の台本。**何を走らせるか**(UDF の組み
//! 立て・結果の適用・画面)は各アプリに残る。gpui も sheet も知らない —
//! だからこのクレートは WASM でも sidecar でも組める。
//!
//! 切り出しの前は同じ機構が3回書かれていた: calc/src/py.rs(全部)、
//! writer/src/py.rs(find_python — 2026-08-07 の .venv 探索の直しが
//! **入っていない**まま)、writer/src/doc.rs(生の bwrap — 時間制限も
//! Flatpak の分岐も無い)。**二重に書いた物は必ずずれる**の実物。

use std::path::PathBuf;

pub mod entry;
pub mod trust;

// ---- 設定の置き場 ----------------------------------------------------------

/// The directory for settings and backups. **`~/.config/aiseed-office`**.
///
/// # Why it lives here
///
/// When the decision about this location is spread around, it always drifts
/// apart (in fact, 9 places each wrote their own path). **Keep it in one
/// place.** pyrun is the bottom layer with no dependencies, and it is visible
/// from lang, face and every app, so it is a convenient home for this (an
/// exception to pyrun's own line, "wanting to add something here is a sign it
/// is not pyrun's job" — this is one path, not a dependency).
///
/// # How the name was corrected (2026-08-16)
///
/// The product was renamed from office to **officework** on 2026-08-08, but
/// the settings directory alone stayed at `~/.config/office` (the owner
/// noticed it). **We have not released yet, so the old name was moved rather
/// than kept.** Two ways to read the settings would make it unclear which one
/// is the real one.
///
/// # There is one definition (2026-08-30)
///
/// The language setting is read from the same `settings.toml`. If two places
/// read it, one of them looks somewhere else and the setting stops taking
/// effect. [`book::lang::settings_path`] decides the location.
pub fn config_dir() -> PathBuf {
    book::lang::settings_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

// ---- Where macros live ------------------------------------------------------
//
// Macros live in the binder (the document's folder), not under the home
// folder. See `entry` for how they are found and written
// (docs/design/python-macro.ja.adoc, stage 1).

/// **利用者が足したパッケージ**の置き場。`<設定の置き場>/.venv`。
///
/// # なぜ同梱の Python に入れさせないか(2026-08-17)
///
/// 「matplotlib は同梱の python に pip で入れられる」と書いていたが、
/// **3つの配り方すべてで壊れる**と分かった:
///
/// - **macOS**: 署名済みの `.app` の中に後から `.so` を足すと**封が破れる**。
///   同じ日に公証を通したばかりで、正面から衝突していた
/// - **Linux(.deb)**: `/opt/officework` は root 所有。`sudo pip` になる
/// - **Windows**: 入るが、入れ物が更新・削除で `{app}\python` を丸ごと消す
///
/// だから**同梱の Python は読むだけの物**にして、足した物は利用者の側に置く。
/// マクロ(funcs / plugins)と同じ置き場なのは、**エディタの設定を要らなく
/// するため**(発注者 2026-08-17「仮想環境と同じ場所にしないと editor の
/// 設定が面倒」)— `~/.config/aiseed-office` を開けば、VS Code も PyCharm も
/// 隣の `.venv` を自分で見つける。綴りを `.venv` にしてあるのはそのため。
pub fn venv_dir() -> PathBuf {
    config_dir().join(".venv")
}

/// 利用者の venv の Python(**在るときだけ**)。無ければ None。
pub fn venv_python() -> Option<PathBuf> {
    let p = if cfg!(windows) {
        venv_dir().join("Scripts/python.exe")
    } else {
        venv_dir().join("bin/python3")
    };
    p.exists().then_some(p)
}

/// pip in the user's venv (the path shown in the guidance. **The path is
/// returned even when it does not exist**).
pub fn venv_pip() -> PathBuf {
    if cfg!(windows) {
        venv_dir().join("Scripts/pip.exe")
    } else {
        venv_dir().join("bin/pip")
    }
}

/// Whether the user's venv is **still working**.
///
/// A venv bakes the path of the Python it was created from into `pyvenv.cfg`,
/// so **it stops working when the app is reinstalled and that path changes**
/// (this happened once on 2026-08-14). If the baked-in target is gone, that is
/// the sign to create the venv again.
pub fn venv_broken() -> bool {
    let cfg = venv_dir().join("pyvenv.cfg");
    let Ok(s) = std::fs::read_to_string(&cfg) else {
        return venv_dir().exists(); // 中身はあるのに cfg が無い = 壊れている
    };
    let home = s
        .lines()
        .find_map(|l| l.strip_prefix("home").map(|r| r.trim_start_matches([' ', '=']).trim()));
    match home {
        Some(h) => !std::path::Path::new(h).exists(),
        None => true,
    }
}

/// 利用者の venv を用意する(**在れば何もしない**)。
///
/// 素の Python(同梱か機械の物)から `--system-site-packages` で作るので、
/// 同梱の標準ライブラリと `officework` はそのまま見えて、**足した物だけ**が
/// 利用者の側に載る。壊れていたら畳んで作り直す。
///
/// 返すのは出来上がった Python。作れなければ理由を返す(**黙って諦めない**)。
pub fn ensure_venv() -> Result<PathBuf, String> {
    if let Some(p) = venv_python() {
        if !venv_broken() {
            return Ok(p);
        }
        // The baked-in path is gone, so delete the venv and create it again
        let _ = std::fs::remove_dir_all(venv_dir());
    }
    let base = base_python();
    let out = command(&base)
        .args(["-m", "venv", "--system-site-packages"])
        .arg(venv_dir())
        .output()
        .map_err(|e| format!("{} を起こせません: {e}", base.display()))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    venv_python().ok_or_else(|| "作った venv に python が居ません".to_string())
}

/// **Guidance on installing.** Prepares the user's venv and returns **a single
/// line they can type as it is**.
///
/// Saying only "please install it with pip" does not tell the user **which
/// pip** to use (a machine normally has several pythons). Here we give the
/// path as well.
///
/// This is called only at the moment we say "... is missing", so **no venv is
/// created for people who do not use Python**. When it could not be created we
/// say plain `pip`, because we do not want to show a path that will not work.
pub fn pip_hint(pkg: &str) -> String {
    match ensure_venv() {
        Ok(_) => format!("{} install {pkg}", venv_pip().display()),
        Err(_) => format!("pip install {pkg}"),
    }
}

/// A macro that is shown as a ribbon button (an `officework.ribbon` entry).
pub struct RibbonDecl {
    /// The entry name (the button runs this entry)
    pub name: String,
    /// The label of the button. **Not translated**: it is the user's own word
    pub label: String,
    /// The icon name (an icons slot). The caller falls back to a default
    pub icon: String,
    /// The ribbon tab to show it in (default "Plugins"; "マクロ" and "Macros" of older files lead there too)
    pub tab: String,
}

/// The ribbon buttons of the `officework.ribbon` entries. **Python does not
/// run**: the label, icon and tab are read as lines from the `.py` (running the
/// user's code to read a declaration would make "it runs only when pressed" a
/// lie).
///
/// The declaration is one plain Python dict, and it is optional now (the entry
/// itself is the declaration; without the dict the label is the entry name):
///
/// ```python
/// リボン = {"ラベル": "月次の締め", "アイコン": "py-list", "タブ": "Plugins"}
/// ```
///
/// The keys can be English (`ribbon` / `label` / `icon` / `tab`). The older
/// keys "札" "絵" "段" are still read (2026-08-21 renamed them; a `.py` that
/// was already written must not stop working).
pub fn ribbon_decls(found: &entry::Found) -> Vec<RibbonDecl> {
    found
        .group(entry::RIBBON)
        .map(|e| {
            let kv = e
                .file
                .as_ref()
                .and_then(|f| std::fs::read_to_string(f).ok())
                .and_then(|src| decl_dict(&src))
                .unwrap_or_default();
            let get = |names: &[&str]| {
                kv.iter().find(|(k, _)| names.contains(&k.as_str())).map(|(_, v)| v.clone())
            };
            RibbonDecl {
                label: get(&["ラベル", "label", "札"]).unwrap_or_else(|| e.name.clone()),
                icon: get(&["アイコン", "icon", "絵"]).unwrap_or_default(),
                tab: get(&["タブ", "tab", "段"]).unwrap_or_else(|| "Plugins".into()),
                name: e.name.clone(),
            }
        })
        .collect()
}

/// `リボン = { … }` の中の `"鍵": "値"` を拾う。**浅い読み手**で足りる —
/// 名乗りは1段の辞書で、入れ子も式も要らない(rpc.rs の JSON と同じ流儀。
/// 依存を増やさない)。見つからなければ `None`
fn decl_dict(src: &str) -> Option<Vec<(String, String)>> {
    let head = src.match_indices('{').find(|(i, _)| {
        // Not in a comment
        if src[..*i].rsplit('\n').next().unwrap_or("").trim_start().starts_with('#') {
            return false;
        }
        let before = src[..*i].trim_end();
        before.strip_suffix('=').is_some_and(|b| {
            let b = b.trim_end();
            b.ends_with("リボン") || b.ends_with("ribbon")
        })
    })?;
    let mut out = Vec::new();
    let mut key: Option<String> = None;
    let mut it = src[head.0 + 1..].chars();
    while let Some(ch) = it.next() {
        match ch {
            '}' => return Some(out),
            '#' => {
                it.by_ref().find(|c| *c == '\n');
            }
            '"' | '\'' => {
                let mut text = String::new();
                loop {
                    match it.next()? {
                        c if c == ch => break,
                        '\\' => match it.next()? {
                            c @ ('"' | '\'' | '\\') => text.push(c),
                            c => text.extend(['\\', c]),
                        },
                        c => text.push(c),
                    }
                }
                match key.take() {
                    Some(k) => out.push((k, text)),
                    None => key = Some(text),
                }
            }
            _ => {}
        }
    }
    None
}

/// .py の中の `def 名前(` を並べる(先頭の桁のものだけ = 入れ子の def は数えない)。
pub fn def_names(src: &str) -> Vec<String> {
    src.lines()
        .filter_map(|l| l.strip_prefix("def "))
        .filter_map(|r| r.split_once('(').map(|(n, _)| n.trim().to_string()))
        .filter(|n| !n.starts_with('_'))
        .collect()
}

// ---- サンドボックス(Cage)---------------------------------------------------

/// サンドボックスの種類。**Flatpak の中では bwrap の入れ子が動かない**(ユーザー名前空間の
/// 入れ子が塞がれている)ので、そこでは公式の入れ子口 flatpak-spawn --sandbox
/// を使う。どちらも組めなければ None — 他所から来たかもしれないコードは
/// サンドボックスの外では実行しない(そう言う)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cage {
    /// 素の Linux: /usr/bin/bwrap
    Bwrap,
    /// Flatpak の中: flatpak-spawn --sandbox(実機での実証はまだ —
    /// packaging/flatpak/README.md の実証項目を参照)
    Flatpak,
    /// サンドボックスが組めない
    None,
}

/// **サンドボックスが「利用者名前空間の制限」で止まったか**(2026-09-05)。
///
/// Ubuntu 24.04 から `kernel.apparmor_restrict_unprivileged_userns = 1` が
/// 既定です。**AppArmor のプロファイルを持たないプロセス**が作る利用者
/// 名前空間は権限を落とされ、bubblewrap は loopback を上げられません。
/// 端末やランチャーから起こしたアプリがちょうどそれに当たります。
///
/// bwrap の言い分そのままでは何のことか分からないので、画面はこれを見て
/// 言い換えます。**直し方は `.deb` が置くプロファイル**で、それが無い機械
/// (tar.gz で置いた・自分で組んだ)では手で置くことになります。
pub fn userns_blocked(stderr: &str) -> bool {
    (stderr.contains("RTM_NEWADDR") || stderr.contains("uid map") || stderr.contains("setting up uid map"))
        && stderr.contains("bwrap")
}

/// いまの環境で組めるサンドボックス。Flatpak の中かは /.flatpak-info で見分ける(公式の印)
pub fn cage_kind() -> Cage {
    if std::path::Path::new("/.flatpak-info").exists() {
        // flatpak-spawn は flatpak-xdg-utils の道具。Flatpak の runtime には居る
        if std::path::Path::new("/usr/bin/flatpak-spawn").exists() {
            Cage::Flatpak
        } else {
            Cage::None
        }
    } else if std::path::Path::new("/usr/bin/bwrap").exists() {
        Cage::Bwrap
    } else {
        Cage::None
    }
}

/// The work folder of one sandboxed run (the place the run reads and writes).
/// Flatpak's `--sandbox-expose` can only show folders under
/// `~/.var/app/$ID/sandbox`, so the place depends on the kind of sandbox.
///
/// Every call gives a new name (a counter that only goes up): the caller removes
/// the folder when its run is over, and two runs at the same time (two open
/// books) must not share one.
pub fn cage_work_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static RUN: AtomicU64 = AtomicU64::new(0);
    let name = format!("{tag}-{}-{}", std::process::id(), RUN.fetch_add(1, Ordering::Relaxed));
    match cage_kind() {
        Cage::Flatpak => {
            // XDG_DATA_HOME is ~/.var/app/$ID/data (set by Flatpak). The sandbox/
            // folder next to it is what flatpak-spawn can show
            let app = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .and_then(|d| d.parent().map(|p| p.to_path_buf()))
                .unwrap_or_else(std::env::temp_dir);
            app.join("sandbox").join(name)
        }
        _ => private_tmp().join(name),
    }
}

/// A temporary folder that only this process (and this user) can use.
///
/// It is created once per process under `std::env::temp_dir()` with a random
/// name (`officework-<16 hex chars>`) by a non-recursive create, so an entry
/// that somebody else planted with the same name makes the create fail instead
/// of being reused. On Unix the mode is 0700. If every attempt fails, this
/// falls back to `temp_dir()` itself so that nothing panics.
pub fn private_tmp() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let base = std::env::temp_dir();
        for _ in 0..8 {
            let mut b = [0u8; 8];
            if getrandom::fill(&mut b).is_err() {
                break;
            }
            let name: String = b.iter().map(|x| format!("{x:02x}")).collect();
            let p = base.join(format!("aiseed-office-{name}"));
            if create_private_dir(&p).is_ok() {
                return p;
            }
        }
        base
    })
    .clone()
}

/// Non-recursive create: fails when the path already exists.
fn create_private_dir(p: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(p)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(p)
    }
}

/// What the venv's `.pth` files point at (folders given as absolute paths).
///
/// `pip install -e` puts a `.pth` into site-packages while the real files stay
/// outside it (pysheet/ in this repository). The sandbox hides /home, so
/// showing only the venv is not enough for import to work. We look these up so
/// that the targets of the `.pth` can also be added to the read-only list
/// (ro_binds)
pub fn editable_paths(venv: &std::path::Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let Ok(libs) = std::fs::read_dir(venv.join("lib")) else { return v };
    for py in libs.flatten() {
        let sp = py.path().join("site-packages");
        let Ok(entries) = std::fs::read_dir(&sp) else { continue };
        for e in entries.flatten() {
            if e.path().extension().is_none_or(|x| x != "pth") {
                continue;
            }
            let Ok(s) = std::fs::read_to_string(e.path()) else { continue };
            for line in s.lines() {
                let p = PathBuf::from(line.trim());
                if p.is_absolute() && p.is_dir() {
                    v.push(p);
                }
            }
        }
    }
    v
}

/// The places a sandbox must show for a macro of a binder (stage 1 of
/// docs/design/python-macro.ja.adoc).
///
/// `binder` is the folder as data: the place the macro may write to. Its `.venv`
/// is shown only when the user trusted the folder ([`trust::is_trusted`]); an
/// untrusted folder is shown as a place for files, not as code.
///
/// * read-only: the binder's `.venv` (trusted folders only) and the user's `.venv` with the folders
///   their `.pth` files point at, the folder of the Python in use, and the
///   folders in `PYTHONPATH`
/// * the binder itself: read-write when `write_binder` is set (a macro the user
///   pressed writes its output files there), read-only otherwise (a cell
///   function only computes a value)
///
/// Nothing wider than the binder is opened. The read-only places are listed in
/// `ro` and the binder in `rw`; [`caged_python_open`] mounts the read-write ones
/// first, so the binder's `.venv` stays read-only inside the writable binder.
pub fn binder_binds(
    py: &std::path::Path,
    binder: Option<&std::path::Path>,
    write_binder: bool,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let mut ro: Vec<PathBuf> = Vec::new();
    let mut rw: Vec<PathBuf> = Vec::new();
    // A venv inside the binder (`.venv`, `venv`, `.env`): its `.pth` targets are shown only
    // when they are inside the binder too (the user did not install that venv himself)
    let user_venv = canon(&venv_dir());
    let binder_canon: Option<PathBuf> = binder.map(canon);
    let mut venvs: Vec<PathBuf> = Vec::new();
    if let Some(b) = binder.filter(|b| trust::is_trusted(b)) {
        venvs.push(b.join(".venv"));
    }
    venvs.push(venv_dir());
    // The root of the Python that was found (the parent of bin) is a venv too
    // when it has a `lib`. A venv under the home folder is hidden by the
    // sandbox, so it is shown by name, and so are the folders its `.pth` points at
    if let Some(root) = py.parent().and_then(|b| b.parent()) {
        venvs.push(root.to_path_buf());
    }
    for v in venvs {
        if v.is_dir() {
            let v = canon(&v);
            let mut targets = editable_paths(&v);
            if let Some(b) = binder_canon.as_ref().filter(|b| v.starts_with(b) && v != user_venv) {
                targets.retain(|t| canon(t).starts_with(b));
            }
            ro.extend(targets);
            ro.push(v);
        }
    }
    if let Some(pp) = std::env::var_os("PYTHONPATH") {
        ro.extend(std::env::split_paths(&pp).filter_map(|p| std::fs::canonicalize(p).ok()));
    }
    if let Some(b) = binder.filter(|b| b.is_dir()) {
        if write_binder {
            rw.push(canon(b));
        } else {
            ro.push(canon(b));
        }
    }
    (ro, rw)
}

/// The Command for running a Python script of a binder **inside the sandbox**;
/// None when no sandbox can be built.
///
/// `extra_rw` is for places outside the binder that must be writable (the
/// folder of the socket of one macro run). The environment variable `OFFICEWORK_BINDER` tells
/// the script which folder its binder is.
pub fn binder_command_caged(
    py: &std::path::Path,
    dir: &std::path::Path,
    binder: Option<&std::path::Path>,
    write_binder: bool,
    extra_rw: &[PathBuf],
) -> Option<std::process::Command> {
    if !cage_works() {
        return None;
    }
    let (ro, mut rw) = binder_binds(py, binder, write_binder);
    rw.extend(extra_rw.iter().cloned());
    let mut c = caged_python_open(cage_kind(), py, dir, &ro, &rw, false)?;
    if let Some(b) = binder {
        c.env("OFFICEWORK_BINDER", b);
    }
    Some(c)
}

/// A command that opens no window of its own. On Windows the app has no console, so a console
/// program such as Python would open a black window for each run.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// Like [`binder_command_caged`], but a plain Python where no sandbox can be
/// built (macOS, Windows, or a machine that forbids user namespaces): a macro
/// the user pressed in his own binder still runs there.
pub fn binder_command(
    py: &std::path::Path,
    dir: &std::path::Path,
    binder: Option<&std::path::Path>,
    write_binder: bool,
    extra_rw: &[PathBuf],
) -> std::process::Command {
    binder_command_caged(py, dir, binder, write_binder, extra_rw).unwrap_or_else(|| {
        let mut c = command(py);
        if let Some(b) = binder {
            c.env("OFFICEWORK_BINDER", b);
        }
        c
    })
}

/// サンドボックスの中で Python を回す Command を組む。dir = cage_work_dir の作業場。
/// ro_binds = 読み取り専用で見せたい場所(.venv や .so の隣 — bwrap だけが使う。
/// Flatpak では /app と runtime が最初から見えている)。None = サンドボックスが組めない
pub fn caged_python(
    py: &std::path::Path,
    dir: &std::path::Path,
    ro_binds: &[PathBuf],
    allow_net: bool,
) -> Option<std::process::Command> {
    caged_python_with(cage_kind(), py, dir, ro_binds, allow_net)
}

/// サンドボックスの種類を外から差せる形(試験が引数の組みを確かめる)
pub fn caged_python_with(
    kind: Cage,
    py: &std::path::Path,
    dir: &std::path::Path,
    ro_binds: &[PathBuf],
    allow_net: bool,
) -> Option<std::process::Command> {
    caged_python_open(kind, py, dir, ro_binds, &[], allow_net)
}

/// The variables of the parent process that the sandbox passes on. API keys and
/// tokens are not in this list and so never reach the code inside. Variables
/// starting with `LC_` are passed too. `XDG_RUNTIME_DIR` is not in it: the code
/// inside learns where its own socket is from `OFFICEWORK_SOCK`, which the
/// caller sets, and never finds the socket of the app.
const CAGE_ENV: &[&str] = &[
    "PATH",
    "LANG",
    "LANGUAGE",
    "TZ",
    "PYTHONPATH",
    "PYTHONUTF8",
    "PYTHONIOENCODING",
    "LD_LIBRARY_PATH",
];

/// Places hidden with an empty tmpfs besides /home, /tmp and /run (bwrap)
const CAGE_HIDDEN_EXTRA: [&str; 3] = ["/media", "/mnt", "/var/tmp"];

/// 読み書きできる場所も見せる形。`rw_binds` は作業場のほかに書ける場所です。
///
/// The caller uses it for the folder of the socket of one macro run
/// (`ops::MacroSock`): the macro writes its own book or document through that
/// socket. The folder may lie under `/tmp`, which `--tmpfs /tmp` hides, so it is
/// shown as it is (bwrap only; Flatpak cannot show it because of the limit of
/// `--sandbox-expose`)
pub fn caged_python_open(
    kind: Cage,
    py: &std::path::Path,
    dir: &std::path::Path,
    ro_binds: &[PathBuf],
    rw_binds: &[PathBuf],
    allow_net: bool,
) -> Option<std::process::Command> {
    match kind {
        Cage::Bwrap => {
            // The sandbox: / is read-only, the home folder, /tmp, /run and the
            // places where other drives show up (/media, /mnt, /var/tmp) are
            // empty, and only the work folder (and what the caller lists) is
            // writable. A document folder under /mnt is shown again by the
            // binds below, which come after the tmpfs mounts
            let mut c = std::process::Command::new("/usr/bin/bwrap");
            // Only the allow-list reaches the child. Callers add their own
            // variables with `.env(..)` afterwards, which keeps working
            c.env_clear();
            for (k, v) in std::env::vars_os() {
                let ks = k.to_string_lossy();
                if CAGE_ENV.contains(&ks.as_ref()) || ks.starts_with("LC_") {
                    c.env(&k, &v);
                }
            }
            c.args([
                "--ro-bind", "/", "/", "--tmpfs", "/home", "--tmpfs", "/tmp", "--tmpfs", "/run",
            ]);
            // Drives mounted outside the home folder and /var/tmp are hidden too.
            // Only when the directory exists: bwrap fails on a missing mount
            // point under the read-only /
            for d in CAGE_HIDDEN_EXTRA {
                if std::path::Path::new(d).is_dir() {
                    c.arg("--tmpfs").arg(d);
                }
            }
            // A home folder outside /home is hidden too (the mounts below come after)
            if let Some(h) = std::env::var_os("HOME").and_then(|h| std::fs::canonicalize(h).ok()) {
                let hidden = ["/home", "/tmp", "/run", "/media", "/mnt", "/var/tmp"];
                if h != std::path::Path::new("/") && !hidden.iter().any(|d| h.starts_with(d)) {
                    c.arg("--tmpfs").arg(&h);
                }
            }
            // Name resolution needs /etc/resolv.conf, which is often a link into /run
            if allow_net {
                if let Ok(r) = std::fs::canonicalize("/etc/resolv.conf") {
                    if r.starts_with("/run") {
                        c.arg("--ro-bind").arg(&r).arg(&r);
                    }
                }
            }
            // The read-write places go first and the read-only ones after them,
            // so that a read-only place inside a read-write one (the binder's
            // .venv inside the binder) stays read-only: the later mount wins
            for p in rw_binds {
                if p.exists() {
                    c.arg("--bind").arg(p).arg(p);
                }
            }
            for p in ro_binds {
                if p.exists() {
                    c.arg("--ro-bind").arg(p).arg(p);
                }
            }
            c.arg("--bind").arg(dir).arg(dir);
            if !allow_net {
                c.arg("--unshare-net");
            }
            c.args(["--unshare-pid", "--unshare-ipc"]);
            c.args([
                "--dev",
                "/dev",
                "--proc",
                "/proc",
                "--die-with-parent",
                "--new-session",
                "--setenv",
                "HOME",
                "/tmp",
                "--",
            ]);
            c.arg(py);
            Some(c)
        }
        Cage::Flatpak => {
            // 公式の入れ子: バスは切れ、ファイルは /app と runtime と
            // expose した作業場だけ。網は --no-network で閉じる
            let name = dir.file_name()?.to_string_lossy().to_string();
            let mut c = std::process::Command::new("flatpak-spawn");
            c.arg("--sandbox");
            c.arg(format!("--sandbox-expose={name}"));
            if !allow_net {
                c.arg("--no-network");
            }
            // The sandbox starts with the environment of the app and not with that of this
            // command, so it is made here: the allow-list, and what the callers add with
            // `.env(..)` ([`with_env_inside`])
            c.args(["--", "/usr/bin/env", "-i"]);
            for (k, v) in std::env::vars() {
                if CAGE_ENV.contains(&k.as_str()) || k.starts_with("LC_") {
                    c.arg(format!("{k}={v}"));
                }
            }
            c.arg("HOME=/tmp");
            c.arg(py);
            Some(c)
        }
        Cage::None => None,
    }
}

/// サンドボックスが**本当に起動できるか**を一度だけ試して控える。
///
/// bwrap があっても、AppArmor がユーザー名前空間を禁じている機械
/// (Ubuntu 24.04 以降の既定 `kernel.apparmor_restrict_unprivileged_userns=1`
/// で、bwrap のプロファイルが無いとき)では `setting up uid map: Permission
/// denied` で落ちます。自分で置いたマクロは、その機械では普通の Python で
/// 走らせます(他所から来たコードの扱いは変えません — そちらは呼ぶ側が
/// `caged_python` の None と同じに断ります)
pub fn cage_works() -> bool {
    static WORKS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WORKS.get_or_init(|| probe_cage(cage_kind()))
}

/// `cage_works` の中身(種類を差せる形)。`/bin/true` をサンドボックスの中で
/// 1回走らせて、終了できたかを見ます
pub fn probe_cage(kind: Cage) -> bool {
    if kind == Cage::None {
        return false;
    }
    let dir = std::env::temp_dir();
    let Some(mut c) =
        caged_python_open(kind, std::path::Path::new("/bin/true"), &dir, &[], &[], false)
    else {
        return false;
    };
    c.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// ---- 実行 -------------------------------------------------------------------

/// 実行が届かなかった理由。**文言はここでは作らない** — 画面の言葉(訳)は
/// アプリの領分なので、アプリが写す(calc/src/py.rs の包みがその場所)
#[derive(Debug)]
pub enum RunErr {
    /// 起動できない(python が無い等)
    Spawn(std::io::Error),
    /// 時間切れ(秒数)— 殺してある
    Timeout(u64),
    /// 待ち合わせの失敗
    Wait(String),
}

/// The variables set on a command of the Flatpak sandbox, put into its arguments: the sandbox
/// does not get them from the command. Any other command stays as it is.
fn with_env_inside(cmd: &std::process::Command) -> Option<std::process::Command> {
    let args: Vec<&std::ffi::OsStr> = cmd.get_args().collect();
    let at = args.iter().position(|a| *a == "-i")? + 1;
    if cmd.get_program() != "flatpak-spawn" {
        return None;
    }
    // Behind the allow-list, so that a value of the caller wins
    let at = at + args[at..].iter().take_while(|a| a.to_string_lossy().contains('=')).count();
    let mut c = std::process::Command::new(cmd.get_program());
    c.args(&args[..at]);
    for (k, v) in cmd.get_envs() {
        if let Some(v) = v {
            let mut kv = k.to_os_string();
            kv.push("=");
            kv.push(v);
            c.arg(kv);
        }
    }
    c.args(&args[at..]);
    if let Some(d) = cmd.get_current_dir() {
        c.current_dir(d);
    }
    Some(c)
}

/// The most that is kept of each output of a run; the rest is read and thrown away
const LARGEST_OUTPUT: usize = 64 << 20;

/// Reads a pipe on a thread of its own into a buffer that can be looked at any time, and says
/// when the pipe is closed
struct Drain {
    kept: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    closed: std::sync::mpsc::Receiver<()>,
}

impl Drain {
    fn of(pipe: Option<impl std::io::Read + Send + 'static>) -> Drain {
        let kept = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (tx, closed) = std::sync::mpsc::channel();
        let into = kept.clone();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 1 << 16];
            if let Some(mut p) = pipe {
                loop {
                    match p.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let mut k = into.lock().unwrap_or_else(|e| e.into_inner());
                            let n = n.min(LARGEST_OUTPUT.saturating_sub(k.len()));
                            k.extend_from_slice(&buf[..n]);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
            }
            let _ = tx.send(());
        });
        Drain { kept, closed }
    }

    /// What was read. A program that the run started and left behind keeps the pipe open: it is
    /// waited for a moment only
    fn text(self) -> String {
        let _ = self.closed.recv_timeout(std::time::Duration::from_secs(2));
        let b = std::mem::take(&mut *self.kept.lock().unwrap_or_else(|e| e.into_inner()));
        String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    }
}

/// Runs a child process with a time limit → (whether it succeeded, stdout, stderr). The
/// outputs are read on threads of their own, so that a full pipe does not stop the child. When
/// the time is up the child is killed: an endless loop in the sandbox does not hold the app.
pub fn run_with_timeout(
    cmd: &mut std::process::Command,
    secs: u64,
) -> Result<(bool, String, String), RunErr> {
    use std::process::Stdio;
    // Pass the certificate location (py_env). **Every run goes through here.**
    // The bundled Python bakes in the path of the machine it was built on, and
    // as it is, every https request fails (2026-08-14). Inside the sandbox /etc
    // is still visible read-only
    for (k, v) in py_env() {
        cmd.env(k, v);
    }
    let mut inside = with_env_inside(cmd);
    let cmd = inside.as_mut().unwrap_or(cmd);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(RunErr::Spawn)?;
    let (out, err) = (Drain::of(child.stdout.take()), Drain::of(child.stderr.take()));
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Ok((st.success(), out.text(), err.text())),
            Ok(None) => {
                if start.elapsed().as_secs() >= secs {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunErr::Timeout(secs));
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(RunErr::Wait(e.to_string())),
        }
    }
}

/// **venv の素にする Python。** 機械に入っている物を使います。
///
/// `find_python` と違って**利用者の venv は見ない** — 自分自身を素にして
/// 作り直すと、入れ子になって元の Python が分からなくなる。
///
/// *同梱の Python は見ません*(2026-08-24 に同梱をやめました)。
fn base_python() -> PathBuf {
    if let Some(p) = std::env::var_os("JO_PYTHON") {
        return p.into();
    }
    "python3".into()
}


/// Looks for the machine's certificate bundle (None when it is not found).
///
/// **A Python that is shipped bakes in its own path.** The bundled python
/// looked for "/install/ssl/cert.pem" on the machine it was built on, which is
/// not there on the machine it was shipped to, so **every https request
/// failed** (hit on 2026-08-14 with the sample weather forecast. The venv on
/// this machine was broken too, still pointing at a path under the old name).
/// So the side that runs Python tells it the machine's bundle through
/// `SSL_CERT_FILE`. The location differs between distributions, so we look in
/// the order they are commonly found
pub fn ca_bundle() -> Option<PathBuf> {
    const CANDS: &[&str] = &[
        "/etc/ssl/certs/ca-certificates.crt",       // Debian/Ubuntu
        "/etc/pki/tls/certs/ca-bundle.crt",         // Fedora/RHEL
        "/etc/ssl/ca-bundle.pem",                   // openSUSE
        "/etc/ssl/cert.pem",                        // Alpine/macOS(Homebrew)
        "/usr/local/etc/openssl/cert.pem",          // macOS(Homebrew の別置き)
    ];
    CANDS.iter().map(PathBuf::from).find(|p| p.exists())
}

/// 子の Python に渡す環境。いまは証明書の道だけ。
/// **既に指されていれば触らない**(利用者の設定が勝つ)
pub fn py_env() -> Vec<(&'static str, String)> {
    if std::env::var_os("SSL_CERT_FILE").is_some() {
        return Vec::new();
    }
    ca_bundle()
        .map(|p| vec![("SSL_CERT_FILE", p.display().to_string())])
        .unwrap_or_default()
}

/// **いま開いている綴り(フォルダ)。** アプリがフォルダを開いたときに置きます。
///
/// エディタと同じで、*作業しているフォルダの `.venv` を最優先*にするためです
/// (2026-08-24 発注者「zed と同じように作業ディレクトリー内の仮想環境を
/// 優先でいいでしょう」)。ここが空なら、今までどおりの順で探します。
static FOLDER: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// いま開いている綴りを教える。アプリがフォルダを開いた回に呼びます。
pub fn set_work_dir(dir: Option<PathBuf>) {
    if let Ok(mut g) = FOLDER.lock() {
        *g = dir;
    }
}

/// いま開いている綴り(試験と、案内の文言のため)。
pub fn work_dir() -> Option<PathBuf> {
    FOLDER.lock().ok().and_then(|g| g.clone())
}

/// The open folder when the user trusted it ([`trust::is_trusted`]), else None.
/// Use this wherever the folder is used as code: its `pyproject.toml`
/// declarations, its `.venv`, the folder on `sys.path`. A place that only needs
/// somewhere to put files uses [`work_dir`].
pub fn trusted_work_dir() -> Option<PathBuf> {
    work_dir().filter(|d| trust::is_trusted(d))
}

/// The folder that [`folder_for_new_macro`] refused last (canonical path). It
/// has no `pyproject.toml` or `.venv`, but something Python would load, so the
/// notice must be shown for it too.
static REFUSED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// The open folder when macros in it are stopped: it is a folder, it is not
/// trusted, and it has code ([`trust::has_code`]) or it is the folder that
/// [`folder_for_new_macro`] refused. The screen says so with this. Once the
/// folder is trusted this is None, so the refusal needs no clearing.
pub fn stopped_work_dir() -> Option<PathBuf> {
    let d = work_dir().filter(|d| d.is_dir() && !trust::is_trusted(d))?;
    if trust::has_code(&d) {
        return Some(d);
    }
    let refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match (refused, std::fs::canonicalize(&d)) {
        (Some(r), Ok(c)) if r == c => Some(d),
        _ => None,
    }
}

/// How many times [`folder_for_new_macro`] refused a folder in this run. A
/// window that closed its notice shows it again after a new refusal, so that
/// the button that trusts the folder is in reach when a macro was refused.
static REFUSALS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The number of refusals so far ([`folder_for_new_macro`]).
pub fn refusals() -> u64 {
    REFUSALS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Why a new macro cannot be made in the open folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewMacroErr {
    /// No folder is open.
    NoFolder,
    /// The folder has code and the user did not trust it.
    Stopped(PathBuf),
}

/// The folder a new macro goes into. A trusted folder is used as it is. A
/// folder that is clean ([`trust::clean_for_auto_trust`]) is trusted on the
/// spot, because the user starts his own macros there. Any other folder stays
/// stopped until the user trusts it. If the trust list cannot be written, the
/// folder is trusted for this run only.
pub fn folder_for_new_macro() -> Result<PathBuf, NewMacroErr> {
    let Some(d) = work_dir().filter(|d| d.is_dir()) else {
        return Err(NewMacroErr::NoFolder);
    };
    if trust::is_trusted(&d) {
        return Ok(d);
    }
    if trust::clean_for_auto_trust(&d) {
        if trust::trust(&d).is_err() {
            trust::trust_in_memory(&d);
        }
        return Ok(d);
    }
    if let Ok(c) = std::fs::canonicalize(&d) {
        *REFUSED.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
    }
    REFUSALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Err(NewMacroErr::Stopped(d))
}

/// The tests that set the open folder take this lock, so that they do not see
/// each other's folder.
#[cfg(test)]
pub(crate) static WORKDIR_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// **人が選んだ Python**(2026-09-04 発注者「自由に環境が選択できるのがいい」)。
///
/// 設定の「Python の場所」です。アプリが起動のときに渡します。
/// **`JO_PYTHON` の次に強い** — 環境変数はその場の差し替えなので、
/// 設定より強いままにします
static CHOSEN: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// 使う Python を教える。空を渡すと「決めていない」に戻ります。
pub fn set_python(p: Option<PathBuf>) {
    if let Ok(mut g) = CHOSEN.lock() {
        *g = p.filter(|x| !x.as_os_str().is_empty());
    }
}

/// 人が選んだ Python(設定の画面に出すため)。
pub fn chosen_python() -> Option<PathBuf> {
    CHOSEN.lock().ok().and_then(|g| g.clone())
}

/// **この機械にある Python を探す**(2026-09-04 発注者「デフォルトは、
/// プロジェクトディレクトリーの .venv にして」「あとよくつかわれるものを
/// さがすようにしたらいい」)。
///
/// 設定の「Python の場所」に並べる候補です。**先頭が既定** — 開いている
/// フォルダの `.venv` です(エディタと同じ作法)。その後は、よく使われる
/// 置き場を順に見ます。
///
/// 実在する物だけを返し、同じ道は1つにまとめます。**中身は確かめません** —
/// polars や matplotlib が入っているかは走らせて分かることで、
/// ここで確かめると窓が開くたびに遅くなります。
pub fn python_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if p.exists() && !out.contains(&p) {
            out.push(p);
        }
    };
    // 1. The virtual environment of the open folder (the default), only when the
    // user trusted the folder. `.venv` first, then `venv` and `.env`.
    if let Some(d) = trusted_work_dir() {
        for the_name in [".venv", "venv", ".env"] {
            push(d.join(the_name).join("bin/python"));
            push(d.join(the_name).join("Scripts/python.exe"));
        }
    }
    // 2. 走っている実行ファイルから遡った `.venv`(綴りの中から起こしたとき)
    if let Ok(exe) = std::env::current_exe() {
        for dir in exe.ancestors().skip(1).take(6) {
            push(dir.join(".venv/bin/python"));
            push(dir.join(".venv/Scripts/python.exe"));
        }
    }
    // 3. **よく使われる置き場。** 家の下の仮想環境と、環境の管理の道具
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for the_name in [".venv", "venv"] {
            push(home.join(the_name).join("bin/python"));
        }
        // uv / conda / mamba / pyenv。いずれも「環境ごとに1つ」の形
        for (base, mid) in [
            (".local/share/uv/python", ""),
            ("miniconda3/envs", "bin/python"),
            ("anaconda3/envs", "bin/python"),
            ("micromamba/envs", "bin/python"),
            (".pyenv/versions", "bin/python"),
            (".virtualenvs", "bin/python"),
        ] {
            let d = home.join(base);
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            let mut got: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .map(|p| if mid.is_empty() { p.join("bin/python3") } else { p.join(mid) })
                .filter(|p| p.exists())
                .collect();
            got.sort();
            for p in got {
                push(p);
            }
        }
        // conda / miniconda の base
        for base in ["miniconda3/bin/python", "anaconda3/bin/python"] {
            push(home.join(base));
        }
    }
    // 4. 機械の Python。**最後** — 仮想環境の方が期待に合います
    for p in ["/usr/local/bin/python3", "/usr/bin/python3", "/opt/homebrew/bin/python3"] {
        push(PathBuf::from(p));
    }
    out
}

/// Finds the Python for the work inside the app.
/// **JO_PYTHON, the one the user chose, the `.venv` of the open folder when the
/// user trusted it, the `.venv` found by walking up from the executable (a
/// development machine), the user's venv, python3.**
/// Whether matplotlib is there is known by running it (status says so).
///
/// The open folder's `.venv` is used only for a trusted folder
/// (docs/design/safety.ja.adoc, decision 2). The `.venv` of the current
/// directory is not looked at: a folder the app was started in is not the
/// user's choice.
///
/// The Python that was shipped inside the app is not looked at (2026-08-24):
/// it is read-only and has neither matplotlib nor polars.
pub fn find_python() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("JO_PYTHON") {
        return p.into();
    }
    // **人が選んだ物**(設定の「Python の場所」)。2026-09-04
    if let Some(p) = chosen_python() {
        return p;
    }
    // The `.venv` of the open folder comes first, as in an editor, but only
    // for a trusted folder. Then the same folder gives the same Python to
    // JupyterLab, the editor and officework.
    if let Some(d) = trusted_work_dir() {
        let p = d.join(".venv/bin/python");
        if p.exists() {
            return p;
        }
        let w = d.join(".venv/Scripts/python.exe"); // Windows の venv
        if w.exists() {
            return w;
        }
    }
    // Walk up from the executable and take the first `.venv` (target/release/
    // officework -> the repository root). Finding one means the app runs from
    // inside the repository, and then the repository's `.venv` (with polars and
    // the rest) is the right one. A shipped executable is not inside a
    // repository, so this passes it by. It comes before the user's venv: when
    // the user's fresh empty venv came first, it won over the repository's
    // `.venv` and polars was gone (2026-08-17). Starting from any directory
    // gives the same Python.
    if let Ok(exe) = std::env::current_exe() {
        for dir in exe.ancestors().skip(1) {
            let p = dir.join(".venv/bin/python");
            if p.exists() {
                return p;
            }
        }
    }
    // The packages the user added live here (~/.config/aiseed-office/.venv). A
    // broken venv is skipped; ensure_venv repairs it.
    if let Some(p) = venv_python() {
        if !venv_broken() {
            return p;
        }
    }
    "python3".into()
}

// ---- 裏方の台本(呼ぶ側がデータを JSON 等で渡す)----------------------------
//
// **これらは「指図 → 答え」の純関数**(2026-08-16 に契約を書き留めた)。
// 呼ぶ側(Rust)が選択範囲を読んで JSON に組み、台本はそれだけを見て
// 答え(画像・CSV・数)を返す。**ブックには触れない** — RPC の口も
// `officework` の取り込みも持たない。
//
// 利用者がリボンに足すマクロ(`officework.ribbon` の entry)は**別の契約**で、押されたら
// RPC で動いているブックを操る。揃えようとすると、こちらの台本に
// 今は無いブックへの手を与えることになる — 見た目のために安全を下げる
// 取引なので、揃えない。**2つの契約があることを書いておく方を選んだ。**

/// グラフの台本(matplotlib)。データは JSON で渡す。
/// 日本語は機械のフォントを matplotlib に登録して出す(豆腐にしない)。
pub const CHART_PY: &str = r#"
import json, sys
import matplotlib
matplotlib.use("Agg")
import numpy as np
from matplotlib import font_manager, pyplot as plt

spec = json.load(open(sys.argv[1], encoding="utf-8"))
if spec.get("font"):
    try:
        font_manager.fontManager.addfont(spec["font"])
        plt.rcParams["font.family"] = font_manager.FontProperties(
            fname=spec["font"]).get_name()
    except Exception:
        pass
labels = spec["labels"]
x = np.arange(len(labels))
series = spec["series"] or [{"name": "", "values": [0] * len(labels)}]
n = len(series)
w = 0.8 / n
fig, ax = plt.subplots(figsize=(6.4, 4.0))
# kind from the spec; bar when missing. Base kinds: bar (column), barh (bar), line, area,
# pie, doughnut, scatter. A base kind takes suffixes: "-stack" (stacked), "-pstack" (100%
# stacked) for bar, barh, line and area; "-marker" for line; "-line" and "-line-marker"
# for scatter (points joined by straight lines). These are the tiles of the Chart gallery.
kind = spec.get("kind", "bar")
parts = kind.split("-")
base = parts[0]
mode = "pstack" if "pstack" in parts else ("stack" if "stack" in parts else "")
marker = "o" if "marker" in parts else ""

def nums(vs):
    return [float("nan") if v is None else v for v in vs]

def zeros(vs):
    return [0 if v is None else v for v in vs]

def as_float(t):
    try:
        return float(str(t).replace(",", ""))
    except ValueError:
        return float("nan")

def stacked_rows():
    # one array per series; empty is 0; 100% stacked divides by the total of each point
    rows = [np.array(zeros(s["values"]), dtype=float) for s in series]
    if mode == "pstack":
        tot = np.sum(np.abs(np.array(rows)), axis=0)
        tot = np.where(tot == 0, 1, tot)
        rows = [r / tot for r in rows]
    return rows

if base in ("pie", "doughnut"):
    # one series only (the other columns are not used); negative or empty is 0
    vals = [0 if (v is None or v < 0) else v for v in series[0]["values"]]
    if sum(vals) > 0:
        if base == "doughnut":
            ax.pie(vals, labels=labels, autopct="%1.0f%%", startangle=90,
                   counterclock=False, pctdistance=0.78,
                   wedgeprops={"width": 0.45})
        else:
            ax.pie(vals, labels=labels, autopct="%1.0f%%", startangle=90,
                   counterclock=False)
    ax.set_aspect("equal")
    if series[0]["name"]:
        ax.set_title(series[0]["name"])
elif base == "scatter":
    # the first column is read as X numbers (not as item names)
    xs = [as_float(t) for t in labels]
    joined = "line" in parts
    for s in series:
        ys = nums(s["values"])
        if joined:
            ax.plot(xs, ys, marker=marker, markersize=4, label=s["name"])
        else:
            ax.scatter(xs, ys, label=s["name"], s=18)
else:
    rows = stacked_rows() if mode else None
    below = np.zeros(len(labels))
    for i, s in enumerate(series):
        if base == "line":
            if mode:
                top = below + rows[i]
                ax.plot(x, top, marker=marker, markersize=4, label=s["name"])
                below = top
            else:
                # **Empty cells cut the line.** The forecast sheet puts actuals and the
                # forecast in separate columns, so joining them as 0 would make a valley
                ax.plot(x, nums(s["values"]), marker=marker, markersize=4,
                        label=s["name"])
        elif base == "area":
            if mode:
                top = below + rows[i]
                ax.fill_between(x, below, top, alpha=0.6, label=s["name"])
                ax.plot(x, top, linewidth=1)
                below = top
            else:
                ys = zeros(s["values"])
                ax.fill_between(x, ys, alpha=0.4, label=s["name"])
                ax.plot(x, ys, linewidth=1)
        elif base == "barh":
            if mode:
                ax.barh(x, rows[i], 0.6, left=below, label=s["name"])
                below = below + rows[i]
            else:
                ax.barh(x + (i - (n - 1) / 2) * w, zeros(s["values"]), w,
                        label=s["name"])
        else:
            if mode:
                ax.bar(x, rows[i], 0.6, bottom=below, label=s["name"])
                below = below + rows[i]
            else:
                ax.bar(x + (i - (n - 1) / 2) * w, zeros(s["values"]), w,
                       label=s["name"])
    if mode == "pstack":
        from matplotlib.ticker import PercentFormatter
        (ax.xaxis if base == "barh" else ax.yaxis).set_major_formatter(
            PercentFormatter(1.0))
    if base == "barh":
        ax.set_yticks(x)
        ax.set_yticklabels(labels)
        ax.invert_yaxis()
    else:
        ax.set_xticks(x)
        ax.set_xticklabels(labels)
        # thin out and tilt the ticks when there are many; straight labels overlap
        if len(labels) > 10:
            step = (len(labels) + 9) // 10
            for k, t in enumerate(ax.get_xticklabels()):
                t.set_visible(k % step == 0)
            for t in ax.get_xticklabels():
                t.set_rotation(45)
                t.set_ha("right")
if n > 1 and base not in ("pie", "doughnut"):
    ax.legend()
fig.tight_layout()
fig.savefig(spec["out"], dpi=100)
"#;

pub const CSV_PY: &str = r#"
import csv, sys

# argv: path [文字コード|auto] [区切り|auto]
path = sys.argv[1]
want_enc = sys.argv[2] if len(sys.argv) > 2 else "auto"
want_delim = sys.argv[3] if len(sys.argv) > 3 else "auto"
raw = open(path, "rb").read()
text = None
used_enc = ""
encs = ("utf-8-sig", "cp932", "latin-1") if want_enc == "auto" else (want_enc,)
for enc in encs:
    try:
        text = raw.decode(enc)
        used_enc = enc
        break
    except UnicodeDecodeError:
        continue
if text is None:
    sys.exit("その文字コードでは読めません" if want_enc != "auto" else "文字コードが判定できません")
if want_delim == "auto":
    try:
        dialect = csv.Sniffer().sniff(text[:4096], delimiters=",\t;")
    except csv.Error:
        dialect = csv.excel_tab if "\t" in text[:4096] else csv.excel
    used_delim = dialect.delimiter
    rows = list(csv.reader(text.splitlines(), dialect))
else:
    used_delim = want_delim
    rows = list(csv.reader(text.splitlines(), delimiter=want_delim))
# 1行目は下ごしらえの報告(使った文字コード・区切り)
meta = "\x01" + "\x1f".join((used_enc, used_delim))
out = meta + "\x1e" + "\x1e".join("\x1f".join(row) for row in rows)
sys.stdout.buffer.write(out.encode("utf-8"))
"#;

// 方程式の台本(EQ_PY)は無くなった。数式はエンジン(typeset::math、
// typst + mitex)が組む(2026-09-02)

/// 図形のスクリプト(matplotlib)。指図は `{"kind": prstGeom の名前, "out": 出力}`。
/// 形は 0〜1 の箱の中の点の並びで持ち、透過 PNG に描きます(色は calc の緑)。
/// 描ける名前は表の画面の図形の一覧(`shape_kind`)と同じです。知らない名前は四角です。
pub const SHAPE_PY: &str = r##"
import json, math, sys
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib import patches

spec = json.load(open(sys.argv[1], encoding="utf-8"))
kind = spec.get("kind", "rect")
FILL = "#D5E8DC"
LINE = "#1B6E3C"
LW = 2.0

# 座標は 0..1 の箱です。y は上が 1 です
def star(n, inner):
    pts = []
    for i in range(2 * n):
        r = 0.5 if i % 2 == 0 else inner
        a = math.pi / 2 + i * math.pi / n
        pts.append((0.5 + r * math.cos(a), 0.5 + r * math.sin(a)))
    return pts

def regular(n):
    return [(0.5 + 0.5 * math.cos(math.pi / 2 + 2 * math.pi * i / n),
             0.5 + 0.5 * math.sin(math.pi / 2 + 2 * math.pi * i / n)) for i in range(n)]

def arrow_right():
    return [(0, 0.3), (0.6, 0.3), (0.6, 0.05), (1, 0.5), (0.6, 0.95), (0.6, 0.7), (0, 0.7)]

def flip_x(pts):
    return [(1 - x, y) for x, y in pts]

def swap(pts):
    return [(y, x) for x, y in pts]

def rot90(pts):
    return [(y, 1 - x) for x, y in pts]

POLY = {
    "rect": [(0, 0), (1, 0), (1, 1), (0, 1)],
    "triangle": [(0.5, 1), (1, 0), (0, 0)],
    "rtTriangle": [(0, 1), (1, 0), (0, 0)],
    "parallelogram": [(0.25, 1), (1, 1), (0.75, 0), (0, 0)],
    "trapezoid": [(0.25, 1), (0.75, 1), (1, 0), (0, 0)],
    "diamond": [(0.5, 1), (1, 0.5), (0.5, 0), (0, 0.5)],
    "pentagon": regular(5),
    "hexagon": [(0.25, 1), (0.75, 1), (1, 0.5), (0.75, 0), (0.25, 0), (0, 0.5)],
    "octagon": [(0.3, 1), (0.7, 1), (1, 0.7), (1, 0.3), (0.7, 0), (0.3, 0), (0, 0.3), (0, 0.7)],
    "plus": [(0.35, 1), (0.65, 1), (0.65, 0.65), (1, 0.65), (1, 0.35), (0.65, 0.35),
             (0.65, 0), (0.35, 0), (0.35, 0.35), (0, 0.35), (0, 0.65), (0.35, 0.65)],
    "rightArrow": arrow_right(),
    "leftArrow": flip_x(arrow_right()),
    "upArrow": swap(arrow_right()),
    "downArrow": [(x, 1 - y) for x, y in swap(arrow_right())],
    "leftRightArrow": [(0, 0.5), (0.25, 0.05), (0.25, 0.3), (0.75, 0.3), (0.75, 0.05), (1, 0.5),
                       (0.75, 0.95), (0.75, 0.7), (0.25, 0.7), (0.25, 0.95)],
    "upDownArrow": swap([(0, 0.5), (0.25, 0.05), (0.25, 0.3), (0.75, 0.3), (0.75, 0.05), (1, 0.5),
                         (0.75, 0.95), (0.75, 0.7), (0.25, 0.7), (0.25, 0.95)]),
    "mathPlus": [(0.4, 0.9), (0.6, 0.9), (0.6, 0.6), (0.9, 0.6), (0.9, 0.4), (0.6, 0.4),
                 (0.6, 0.1), (0.4, 0.1), (0.4, 0.4), (0.1, 0.4), (0.1, 0.6), (0.4, 0.6)],
    "mathMinus": [(0.1, 0.6), (0.9, 0.6), (0.9, 0.4), (0.1, 0.4)],
    "flowChartProcess": [(0, 0), (1, 0), (1, 1), (0, 1)],
    "flowChartDecision": [(0.5, 1), (1, 0.5), (0.5, 0), (0, 0.5)],
    "flowChartInputOutput": [(0.2, 1), (1, 1), (0.8, 0), (0, 0)],
    "star4": star(4, 0.2),
    "star5": star(5, 0.22),
    "star6": star(6, 0.3),
    "star8": star(8, 0.35),
    "wedgeRectCallout": [(0, 1), (1, 1), (1, 0.3), (0.45, 0.3), (0.25, 0), (0.3, 0.3), (0, 0.3)],
    "path": [(0.05, 0.1), (0.5, 0.9), (0.95, 0.1)],
}

fig = plt.figure(figsize=(2.4, 1.6))
ax = fig.add_axes([0.04, 0.04, 0.92, 0.92])
ax.set_xlim(0, 1)
ax.set_ylim(0, 1)
ax.set_aspect("auto")
ax.axis("off")
kw = dict(facecolor=FILL, edgecolor=LINE, linewidth=LW, joinstyle="round")

def add_poly(pts, **k):
    ax.add_patch(patches.Polygon(pts, closed=True, **k))

if kind in POLY:
    add_poly(POLY[kind], **kw)
elif kind == "roundRect":
    ax.add_patch(patches.FancyBboxPatch((0.03, 0.03), 0.94, 0.94,
                 boxstyle="round,pad=0,rounding_size=0.15", mutation_aspect=1.5, **kw))
elif kind in ("ellipse", "flowChartConnector"):
    ax.add_patch(patches.Ellipse((0.5, 0.5), 0.98, 0.98, **kw))
elif kind == "flowChartTerminator":
    # 両端が半円の箱。半円は点を並べて作ります
    pts = []
    for i in range(25):
        a = -math.pi / 2 + math.pi * i / 24
        pts.append((0.8 + 0.2 * math.cos(a), 0.5 + 0.3 * math.sin(a)))
    for i in range(25):
        a = math.pi / 2 + math.pi * i / 24
        pts.append((0.2 + 0.2 * math.cos(a), 0.5 + 0.3 * math.sin(a)))
    add_poly(pts, **kw)
elif kind == "flowChartDocument":
    pts = [(0, 1), (1, 1), (1, 0.2)]
    for i in range(21):
        t = i / 20
        pts.append((1 - t, 0.2 + 0.12 * math.sin(2 * math.pi * t)))
    add_poly(pts, **kw)
elif kind == "wedgeEllipseCallout":
    pts = []
    for i in range(48):
        a = 2 * math.pi * i / 48
        pts.append((0.5 + 0.48 * math.cos(a), 0.62 + 0.36 * math.sin(a)))
    # 尻尾は左下へ出します
    pts = pts[:30] + [(0.2, 0.0)] + pts[33:]
    add_poly(pts, **kw)
elif kind == "mathMultiply":
    pts = [(0.15, 0.25), (0.25, 0.15), (0.5, 0.4), (0.75, 0.15), (0.85, 0.25), (0.6, 0.5),
           (0.85, 0.75), (0.75, 0.85), (0.5, 0.6), (0.25, 0.85), (0.15, 0.75), (0.4, 0.5)]
    add_poly(pts, **kw)
elif kind == "mathEqual":
    add_poly([(0.1, 0.72), (0.9, 0.72), (0.9, 0.56), (0.1, 0.56)], **kw)
    add_poly([(0.1, 0.44), (0.9, 0.44), (0.9, 0.28), (0.1, 0.28)], **kw)
elif kind == "mathNotEqual":
    add_poly([(0.1, 0.72), (0.9, 0.72), (0.9, 0.56), (0.1, 0.56)], **kw)
    add_poly([(0.1, 0.44), (0.9, 0.44), (0.9, 0.28), (0.1, 0.28)], **kw)
    ax.plot([0.3, 0.7], [0.08, 0.92], color=LINE, linewidth=LW * 1.5)
elif kind == "line":
    ax.plot([0.02, 0.98], [0.5, 0.5], color=LINE, linewidth=LW)
else:
    add_poly(POLY["rect"], **kw)

fig.savefig(spec["out"], dpi=200, transparent=True)
"##;

/// ピボットの台本(polars)。指図は JSON、答えは CSV 取り込みと同じ
/// 区切りの印(\x1e 行 / \x1f 欄)で返す。
/// **予測シートの中身**(2026-08-22。台帳の [大])。
///
/// 加法の Holt-Winters(指数平滑)です。水準・傾き・季節の3つを、
/// 1期先の誤差で少しずつ直しながら進みます。α・β・γ は当てはまりが
/// いちばん良くなる所を scipy が探します。
///
/// **季節の長さは自動で選びます。**ただし2つの条件を付けました。
///
/// * 3周期ぶん無い長さは試さない(2周期では、たまたま似た形が2度出ただけの
///   ものを季節と呼んでしまいます)
/// * 季節の振れが雑音の2倍に届かないなら季節としない(ただの上り坂+雑音に
///   季節 3 を見つけたので足しました)
///
/// 区間は ETS(A,A,A) の分散の式から出します。**見込みであって約束では
/// ありません** — 呼ぶ側はそう言って出します。
pub const FORECAST_PY: &str = r#"
import json, sys
import numpy as np
from scipy.optimize import minimize
from scipy.stats import norm

spec = json.load(open(sys.argv[1], encoding="utf-8"))
y = np.asarray(spec["values"], dtype=float)
h = int(spec.get("horizon", 6))
conf = float(spec.get("conf", 0.95))
want_m = int(spec.get("season", 0))
n = len(y)

def 組む(y, m, a, b, g):
    """加法の Holt-Winters。返しは (1期先の予測の列, 最後の水準, 傾き, 季節)"""
    if m > 1:
        mu = float(y[:m].mean())
        tr = (float(y[m:2 * m].mean()) - mu) / m if n >= 2 * m else 0.0
        # **季節の初期値から傾きを抜く。**抜かないと、1周期の中の上り坂まで
        # 季節だと思い込み、当てはまりが悪くなる(見本の SSE が 2744 → 0.0)
        sea = [float(y[i] - (mu + (i - (m - 1) / 2) * tr)) for i in range(m)]
        lvl = mu - ((m - 1) / 2 + 1) * tr
    else:
        lvl, tr, sea = y[0], (y[1] - y[0]) if n > 1 else 0.0, [0.0]
    fit = []
    for t in range(n):
        s = sea[t % m] if m > 1 else 0.0
        f = lvl + tr + s
        fit.append(f)
        e = y[t] - f
        lvl2 = lvl + tr + a * e
        tr = tr + a * b * e
        if m > 1:
            sea[t % m] = s + g * e
        lvl = lvl2
    return np.asarray(fit), lvl, tr, sea

def sse(p, y, m):
    a, b, g = p
    fit, _, _, _ = 組む(y, m, a, b, g)
    r = y - fit
    v = float(np.sum(r * r))
    return v if np.isfinite(v) else 1e18

def 合わせる(y, m):
    best = None
    for start in ((0.3, 0.1, 0.1), (0.6, 0.05, 0.3), (0.05, 0.01, 0.5)):
        r = minimize(sse, start, args=(y, m), method="L-BFGS-B",
                     bounds=[(1e-4, 0.999)] * 3)
        if best is None or r.fun < best.fun:
            best = r
    a, b, g = best.x
    fit, lvl, tr, sea = 組む(y, m, a, b, g)
    k = 3 + (m if m > 1 else 1)
    s2 = float(best.fun) / max(n - k, 1)
    # AICc。季節を増やすほど当てはまるので、罰を付けて選ぶ
    ll = -0.5 * n * (np.log(2 * np.pi * max(s2, 1e-12)) + 1)
    aic = -2 * ll + 2 * k
    aicc = aic + (2 * k * (k + 1) / (n - k - 1)) if n - k - 1 > 0 else aic + 1e6
    return dict(m=m, a=a, b=b, g=g, fit=fit, lvl=lvl, tr=tr, sea=sea, s2=s2, aicc=aicc)

# 季節の長さを選ぶ。**2周期ぶん無ければその長さは試さない**
# **3周期ぶん無い長さは試さない。**2周期では、たまたま似た形が2度出ただけの
# ものを季節と呼んでしまう
候補 = [1]
if want_m > 1:
    候補 = [want_m] if n >= 2 * want_m else [1]
elif want_m == 0:
    候補 += [m for m in range(2, min(n // 3, 24) + 1)]
結果 = [合わせる(y, m) for m in 候補]
無季節 = 結果[0]
季節あり = [r for r in 結果[1:]]
best = 無季節
if 季節あり:
    c = min(季節あり, key=lambda r: r["aicc"])
    # **はっきり良いときだけ季節を採る。**AICc が 2 以上良ければ「はっきり」
    # (統計の慣例)。僅差なら季節なしに倒す — 無い季節を見つける方が害が大きい
    # **季節の振れが雑音より大きいこと**も条件にする。AICc だけだと、
    # ただの上り坂+雑音に季節 3 を見つけてしまう(実際に踏んだ)。
    # 振れ幅が残差の2倍に届かないなら、それは季節ではなく雑音
    振れ = max(c["sea"]) - min(c["sea"])
    if c["aicc"] < 無季節["aicc"] - 2.0 and 振れ >= 2 * np.sqrt(c["s2"]):
        best = c
m, a, b, g = best["m"], best["a"], best["b"], best["g"]
lvl, tr, sea = best["lvl"], best["tr"], best["sea"]

fc, lo, up = [], [], []
z = float(norm.ppf(0.5 + conf / 2))
cum = 0.0
for j in range(1, h + 1):
    s = sea[(n + j - 1) % m] if m > 1 else 0.0
    v = lvl + j * tr + s
    fc.append(float(v))
    if j > 1:
        c = a * (1 + (j - 1) * b) + (g if (m > 1 and (j - 1) % m == 0) else 0.0)
        cum += c * c
    sd = np.sqrt(best["s2"] * (1 + cum))
    lo.append(float(v - z * sd))
    up.append(float(v + z * sd))

print(json.dumps({
    "ok": True, "season": m, "alpha": a, "beta": b, "gamma": g,
    "sigma": float(np.sqrt(best["s2"])),
    "fit": [float(x) for x in best["fit"]],
    "forecast": fc, "lower": lo, "upper": up,
}, ensure_ascii=False, separators=(",", ":")))
"#;

/// **PDF の表を取り出す。**
///
/// PDF に「表」という構造はありません。あるのは字と、字の置かれた座標と、
/// 線だけです。だから表は**推し量る**ことになります。外すと、数字が黙って
/// 隣の桁へずれます。そこでこの台本は、
///
/// * まず**罫線で**切ります(`lines`)。線が引いてある表はこれで正確に取れます
/// * 線が無ければ**文字の位置で**切ります(`text`)
/// * **どちらで取ったかを必ず返します**(`lines` か `text`)。呼ぶ側は
///   それを訳して画面に出します。台本は鍵だけを返し、画面の字は作りません
///
/// 返すのは JSON で、ページごと・表ごとのセルです。**この台本は何も書き
/// 込みません** — 人が見て、押してから流し込みます。
pub const PDF_TABLE_PY: &str = r#"
import sys
import pdfplumber

path = sys.argv[1]
out = []
with pdfplumber.open(path) as pdf:
    for pno, page in enumerate(pdf.pages, start=1):
        # 罫線で切る。線の引いてある表はこれが正確
        found = []
        for how, settings in (
            ("lines", {"vertical_strategy": "lines", "horizontal_strategy": "lines"}),
            ("text", {"vertical_strategy": "text", "horizontal_strategy": "text"}),
        ):
            try:
                tables = page.extract_tables(settings)
            except Exception:
                tables = []
            # 1行1列しかないものは表ではない(ただの段落)
            tables = [t for t in tables if t and len(t) > 1 and max(len(r) for r in t) > 1]
            if tables:
                found = [(how, t) for t in tables]
                break
        for how, t in found:
            grid = [["" if c is None else str(c).replace("\n", " ").strip() for c in row]
                    for row in t]
            # 空だけの行は落とす。文字の位置で切ると、行の隙間が1行として
            # 出てくることがある(実物で見た)。**中身のある行は落としません**
            grid = [r for r in grid if any(c for c in r)]
            if len(grid) < 2:
                continue
            w = max(len(r) for r in grid)
            for r in grid:
                r.extend([""] * (w - len(r)))
            # 右端の空だけの列も落とす(同じ理由)
            while w > 1 and all(r[w - 1] == "" for r in grid):
                for r in grid:
                    r.pop()
                w -= 1
            out.append({"page": pno, "how": how, "rows": grid})

# 返しは区切り文字づけ(この形はこちらで決めたもの。JSON は要らない)
#   表と表 = \x1d / 見出しと中身 = \x1e / 行と行 = \x1e / セルとセル = \x1f
#   各表の頭は  ページ番号 \x1f 取り方(lines / text)
parts = []
for t in out:
    head = str(t["page"]) + "\x1f" + t["how"]
    body = "\x1e".join("\x1f".join(r) for r in t["rows"])
    parts.append(head + "\x1e" + body)
sys.stdout.write("\x1d".join(parts))
"#;

pub const PIVOT_PY: &str = r#"
import json, sys
import polars as pl

spec = json.load(open(sys.argv[1], encoding="utf-8"))
headers = spec["headers"]
data = {h: [row[i] for row in spec["rows"]] for i, h in enumerate(headers)}
df = pl.DataFrame(data)
# 絞り込み(見出しの ▼)。隠す値を先に落としてから集計する
for _f, _vs in spec.get("hide", []):
    if _f in df.columns and _vs:
        df = df.filter(~pl.col(_f).is_in(_vs))

# グループ化(第2版)。日付は 月/四半期/年 の札に、数は幅Nの帯に置き換える
def _grouped(col, unit):
    if unit.startswith("幅:"):
        w = float(unit[2:])
        f = pl.col(col).cast(pl.Float64, strict=False)
        lo = (f / w).floor() * w
        def _n(x):
            return str(int(x)) if float(x).is_integer() else str(x)
        # 帯の札は数字の幅で右詰め — 文字順でも 0〜49 < 50〜99 < 100〜149 に並ぶ
        _mx = df[col].cast(pl.Float64, strict=False).max()
        _wid = len(_n((_mx // w) * w + w - (1 if w.is_integer() else 0))) if _mx is not None else 0
        return (pl.when(f.is_null()).then(pl.col(col))
                .otherwise(lo.map_elements(
                    lambda v: (_n(v).rjust(_wid) + "〜" +
                               _n(v + w - (1 if w.is_integer() else 0)).rjust(_wid)),
                    return_dtype=pl.String)))
    d = pl.col(col).str.strptime(pl.Date, "%Y-%m-%d", strict=False)
    d2 = pl.col(col).str.strptime(pl.Date, "%Y/%m/%d", strict=False)
    d = pl.coalesce(d, d2)
    if unit == "years":
        out = d.dt.strftime("%Y年")
    elif unit == "quarters":
        out = (d.dt.year().cast(pl.String) + "年Q" +
               ((d.dt.month() + 2) // 3).cast(pl.String))
    else:  # months
        out = d.dt.strftime("%Y-%m")
    # 日付として読めない値はそのまま残す(黙って落とさない)
    return pl.when(d.is_null()).then(pl.col(col)).otherwise(out)

for _f, _u in spec.get("group", []):
    if _f in df.columns:
        df = df.with_columns(_grouped(_f, _u).alias(_f))
val, agg = spec["value"], spec["agg"]
# **画面に出る札は Rust が訳して渡します**(2026-08-26)。台本は鍵で
# 処理し、字は訳で書きます — ここから対訳表は引けません
AGG_LABEL = spec.get("agg_label", agg)
SUB_LABEL = spec.get("subtotal_label", "{} subtotal")
GRAND_LABEL = spec.get("grand_label", "Grand totals")
if agg != "count":
    # 数にならないものは null(集計から外れる)
    df = df.with_columns(pl.col(val).cast(pl.Float64, strict=False))
idx, cols = spec["index"], spec["columns"]
# **粒と集計の名前は英語で受けます**(2026-08-26 の移行)。Rust 側が
# 品書きの鍵をそのまま渡すので、鍵が英語になったらここも英語です
FN = {"sum": "sum", "average": "mean", "count": "len",
      "maximum": "max", "minimum": "min"}

def agg_expr():
    return {"sum": pl.sum(val), "average": pl.mean(val),
            "count": pl.len().alias(val),
            "maximum": pl.max(val), "minimum": pl.min(val)}[agg]

def table(frame, index):
    if cols:
        return frame.pivot(cols, index=index, values=val,
                           aggregate_function=FN[agg], sort_columns=True).sort(index)
    return frame.group_by(index).agg(agg_expr()).sort(index)

def stub(frame, label, index):
    # index の1列目に札を立て、残りを空にした複製。ピボットに通すことで
    # 列名の並びを main と揃えたまま「1行に集めた」答えが得られる
    ex = [pl.lit(label).alias(index[0])] + [pl.lit("").alias(i) for i in index[1:]]
    return frame.with_columns(ex)

def row_total(frame, index):
    # 行ごとの総計(列に広げたぶんを全部まとめた値)。集計の種類を守る
    return {tuple(r[:-1]): r[-1]
            for r in frame.group_by(index).agg(agg_expr().alias("_t")).rows()}

main = table(df, idx)
# 値のフィルター(第2版)。集計した後の行に掛ける — 列に広げていれば
# 行の総計、そうでなければ値の列そのもの
vf = spec.get("vfilter")
if vf:
    _op, _th = vf
    _OPS = {">": lambda x: x > _th, ">=": lambda x: x >= _th,
            "<": lambda x: x < _th, "<=": lambda x: x <= _th,
            "=": lambda x: x == _th}
    _keys = row_total(df, idx) if cols else None
    def _row_ok(r):
        x = _keys.get(tuple(r[:len(idx)])) if _keys is not None else r[-1]
        try:
            return x is not None and _OPS[_op](float(x))
        except (TypeError, ValueError, KeyError):
            return False
    main = pl.DataFrame([list(r) for r in main.rows() if _row_ok(r)],
                        schema=main.schema, orient="row") if main.height else main
    # フィルター後の物差しで小計・総計も出す — 見えない行を数えない
    df = df.filter(
        pl.concat_str([pl.col(i).cast(pl.String) for i in idx], separator="\x1f")
        .is_in([chr(31).join(str(v) for v in r[:len(idx)]) for r in main.rows()])
        if main.height else pl.lit(False))
tot_col = spec["totals"] and bool(cols)
tots = row_total(df, idx) if tot_col else {}

out = []  # (種別, 欄) 種別: d=データ s=小計 b=空行 t=総計

sub = None
if spec["subtotals"] and len(idx) >= 2:
    sub = {r[0]: list(r[1:]) for r in table(df, [idx[0]]).rows()}
    sub_tots = row_total(df, [idx[0]]) if tot_col else {}

# 1つ目の見出しで束ねながら吐く(小計・空行はその区切りごと)
groups = []
for r in main.rows():
    if groups and groups[-1][0] == r[0]:
        groups[-1][1].append(r)
    else:
        groups.append((r[0], [r]))

for g, rs in groups:
    prev = None
    for r in rs:
        cells = list(r)
        if spec["compact"] and prev is not None:
            # 繰り返しの見出しを空欄に(コンパクト形式)
            for i in range(len(idx)):
                if cells[i] == prev[i]:
                    cells[i] = ""
                else:
                    break
        if tot_col:
            cells.append(tots.get(tuple(r[:len(idx)])))
        out.append(("d", cells))
        prev = list(r)
    if sub is not None:
        cells = [SUB_LABEL.replace("{}", str(g))] + [""] * (len(idx) - 1) + sub[g]
        if tot_col:
            cells.append(sub_tots.get((g,)))
        out.append(("s", cells))
    if spec["blank_rows"] and len(idx) >= 2:
        out.append(("b", [""] * (len(main.columns) + (1 if tot_col else 0))))

if spec["totals"] and df.height:
    cells = list(table(stub(df, GRAND_LABEL, idx), idx).rows()[0])
    if tot_col:
        cells.append(df.select(agg_expr()).item())
    out.append(("t", cells))

# 並べ替え(2026-08-13、台帳「ピボットの並べ替え」)。
# **小計・空行を出しているときは掛けない** — 「d」の塊の間に区切りが
# 挟まっており、並べ替えると区切りと中身の対応が崩れるため。黙って
# 崩さずに、掛けなかったことを答えに載せる
_so = spec.get("sort", "")
if _so:
    _n = len(idx)
    _pos = [k for k, (kind, _c) in enumerate(out) if kind == "d"]
    _block = bool(_pos) and (_pos[-1] - _pos[0] + 1) == len(_pos)
    # 断るのは呼ぶ側(calc)の役目。ここは念のための素通し
    if _block and _pos:
        _rows = [out[k][1] for k in _pos]
        def _label(c):
            return tuple("" if x is None else str(x) for x in c[:_n])
        def _val(c):
            v = c[_n] if len(c) > _n else None
            return v if isinstance(v, (int, float)) else float("-inf")
        if _so == "見出しの昇順":
            _rows.sort(key=_label)
        elif _so == "見出しの降順":
            _rows.sort(key=_label, reverse=True)
        elif _so == "値の大きい順":
            _rows.sort(key=_val, reverse=True)
        elif _so == "値の小さい順":
            _rows.sort(key=_val)
        for k, c in zip(_pos, _rows):
            out[k] = ("d", c)

# 計算の種類(比率・累計・差)。データ行の値の欄だけを置き換える。
# **累計と差は小計・総計を出さない**(積み上げの途中に総計が挟まると
# 読み違えるため)ので、呼ぶ側が totals/subtotals を落として渡す
_sa = spec.get("show_as", "")
if _sa:
    _n = len(idx)  # 見出しの欄数。ここから右が値
    _cells = [c for k, c in out if k == "d"]
    if _sa == "比率":
        # 総計(全データの集計)を 100% とする
        _g = df.select(agg_expr()).item() if df.height else None
        for c in _cells:
            for j in range(_n, len(c)):
                v = c[j]
                c[j] = (v / _g) if (isinstance(v, (int, float)) and _g) else None
    elif _sa in ("累計", "差"):
        _prev = [None] * (max((len(c) for c in _cells), default=0))
        for c in _cells:
            for j in range(_n, len(c)):
                v = c[j]
                p = _prev[j]
                if isinstance(v, (int, float)):
                    if _sa == "累計":
                        c[j] = v + (p if isinstance(p, (int, float)) else 0)
                        _prev[j] = c[j]
                    else:
                        c[j] = (v - p) if isinstance(p, (int, float)) else None
                        _prev[j] = v
                else:
                    c[j] = None

def s(v):
    if v is None:
        return ""
    if _sa == "比率" and isinstance(v, float):
        return "%.1f%%" % (v * 100.0)
    if isinstance(v, float):
        return "%g" % v
    return str(v)

head = list(main.columns) + ([GRAND_LABEL] if tot_col else [])
lines = []
if cols:
    # Excel と同じ1行目の札: 「合計 / 金額」と、列に広げた見出し(月)
    label = [f"{AGG_LABEL} / {val}"] + [""] * (len(idx) - 1) + [" / ".join(cols)]
    label += [""] * (len(head) - len(label))
    lines.append("l\x1f" + "\x1f".join(label))
else:
    # 列が無いときは値の列の見出しを「合計 / 金額」に(Excel と同じ)
    head[-2 if tot_col else -1] = f"{AGG_LABEL} / {val}"
lines.append("h\x1f" + "\x1f".join(head))
for kind, cells in out:
    lines.append(kind + "\x1f" + "\x1f".join(s(v) for v in cells))
sys.stdout.buffer.write("\x1e".join(lines).encode("utf-8"))
"#;

/// **同梱の台本の一覧**(名前, 中身)。読む道を作るために名前を付けた
/// — 何が入っているかを見せない物は、直せるかどうかも判断できない。
/// 走らせる道はここからは開かない(呼ぶ側が指図を組んで初めて動く)
pub const BUNDLED: &[(&str, &str)] = &[
    ("chart", CHART_PY),
    ("pivot", PIVOT_PY),
    ("pdf_table", PDF_TABLE_PY),
    ("forecast", FORECAST_PY),
    ("csv", CSV_PY),
];

#[cfg(test)]
mod venv_tests {
    use super::*;

    /// 置き場は**マクロと同じフォルダの中**。エディタで開いたときに
    /// 隣に居ることがこの決めの理由(発注者 2026-08-17)
    #[test]
    fn venv_sits_with_the_macros() {
        assert_eq!(venv_dir().parent(), Some(config_dir().as_path()));
        assert_eq!(venv_dir().file_name().unwrap(), ".venv");
    }

    /// **If the baked-in base Python is gone, the venv is broken.**
    /// A venv keeps the path it was created with in pyvenv.cfg, so it stops
    /// working when the app is reinstalled and that path changes (hit once on
    /// 2026-08-14)
    #[test]
    fn venv_without_python_is_detected_as_broken() {
        let dir = std::env::temp_dir().join(format!("ow-venv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let check = |cfg: &str| -> bool {
            let home = cfg
                .lines()
                .find_map(|l| l.strip_prefix("home").map(|r| r.trim_start_matches([' ', '=']).trim()));
            match home {
                Some(h) => !std::path::Path::new(h).exists(),
                None => true,
            }
        };
        // Pointing at a path that exists means it is not broken
        assert!(!check(&format!("home = {}\n", dir.display())), "在る径路を壊れていると言った");
        // Pointing at a path that is gone means it is broken
        assert!(check("home = /nowhere/bin\n"), "消えた径路を見逃した");
        // home が無い pyvenv.cfg も壊れている扱い
        assert!(check("version = 3.14.6\n"), "home の無い cfg を見逃した");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The pip path is **returned even when it does not exist** (it is shown in
    /// the guidance)
    #[test]
    fn pip_path_is_always_printable_for_guidance() {
        let p = venv_pip();
        assert!(p.starts_with(venv_dir()));
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("pip"), "pip ではない: {name}");
    }
}

#[cfg(test)]
mod cage_tests {
    use super::*;

    #[test]
    fn private_tmp_is_one_private_folder() {
        let a = private_tmp();
        assert!(a.is_dir());
        assert_eq!(a, private_tmp());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if a != std::env::temp_dir() {
                let m = std::fs::metadata(&a).unwrap().permissions().mode();
                assert_eq!(m & 0o777, 0o700);
            }
        }
    }

    fn args_of(c: &std::process::Command) -> Vec<String> {
        std::iter::once(c.get_program().to_string_lossy().to_string())
            .chain(c.get_args().map(|a| a.to_string_lossy().to_string()))
            .collect()
    }

    #[test]
    fn bwrap_sandbox_blocks_network_by_default() {
        let d = PathBuf::from("/tmp/jo-py-1");
        let py = std::path::Path::new("python3");
        let c = caged_python_with(Cage::Bwrap, py, &d, &[], false).unwrap();
        let a = args_of(&c);
        assert_eq!(a[0], "/usr/bin/bwrap");
        assert!(a.contains(&"--unshare-net".into()), "網が切れていない: {a:?}");
        assert!(a.contains(&"--die-with-parent".into()));
        // /run is hidden, and processes and IPC are separate
        let i = a.iter().position(|x| x == "/run").expect("/run is not hidden");
        assert_eq!(a[i - 1], "--tmpfs");
        assert!(a.contains(&"--unshare-pid".into()), "{a:?}");
        assert!(a.contains(&"--unshare-ipc".into()), "{a:?}");
        // The environment is cleared and only the allow-list is copied
        let envs: Vec<_> = c.get_envs().collect();
        assert!(envs.iter().all(|(k, _)| {
            let k = k.to_string_lossy();
            CAGE_ENV.contains(&k.as_ref()) || k.starts_with("LC_")
        }), "{envs:?}");
        // net を許したときだけ網が通る
        let c2 = caged_python_with(Cage::Bwrap, py, &d, &[], true).unwrap();
        assert!(!args_of(&c2).contains(&"--unshare-net".into()));
    }

    /// ソケットの置き場は読み書きで見せる(`--bind` で並ぶ)。
    /// 無い場所は黙って飛ばす — 置き場がまだ無い機械で bwrap が落ちない
    #[test]
    fn bwrap_sandbox_exposes_the_socket_dir_read_write() {
        let d = PathBuf::from("/tmp/jo-py-2");
        let py = std::path::Path::new("python3");
        // /tmp は --tmpfs と HOME にも出るので、別の実在する場所で見る
        let sock = std::env::current_dir().unwrap();
        let c = caged_python_open(Cage::Bwrap, py, &d, &[], std::slice::from_ref(&sock), false).unwrap();
        let a = args_of(&c);
        let s = sock.to_string_lossy().to_string();
        let i = a.iter().position(|x| *x == s).expect("置き場が並んでいない");
        assert_eq!(a[i - 1], "--bind", "読み書きで見せていない: {a:?}");
        assert_eq!(a[i + 1], s);
        // 無い場所は飛ばす
        let c2 = caged_python_open(
            Cage::Bwrap,
            py,
            &d,
            &[],
            &[PathBuf::from("/nonexistent/aiseed-office-sock")],
            false,
        )
        .unwrap();
        assert!(!args_of(&c2).iter().any(|x| x.contains("nonexistent")));
    }

    /// The tmpfs mounts come before the binds, or a bind would be hidden again
    #[test]
    fn bwrap_hides_run_before_the_binds() {
        let d = PathBuf::from("/tmp/jo-py-3");
        let py = std::path::Path::new("python3");
        let sock = std::env::current_dir().unwrap();
        let c = caged_python_open(Cage::Bwrap, py, &d, &[], std::slice::from_ref(&sock), false).unwrap();
        let a = args_of(&c);
        let run = a.iter().position(|x| x == "/run").unwrap();
        let bind = a.iter().position(|x| *x == sock.to_string_lossy()).unwrap();
        assert!(run < bind, "{a:?}");
        // The home folder outside /home is hidden, before the binds
        if let Some(h) = std::env::var_os("HOME").and_then(|h| std::fs::canonicalize(h).ok()) {
            let outside = h != std::path::Path::new("/")
                && !["/home", "/tmp", "/run", "/media", "/mnt", "/var/tmp"]
                    .iter()
                    .any(|d| h.starts_with(d));
            let hs = h.to_string_lossy().to_string();
            let hidden = a.windows(2).any(|w| w[0] == "--tmpfs" && w[1] == hs);
            assert_eq!(hidden, outside, "{a:?}");
        }
    }

    /// /media, /mnt and /var/tmp are empty when they exist, and a read-write
    /// bind under one of them comes after its tmpfs
    #[test]
    fn bwrap_hides_drive_places_before_the_binds() {
        let d = PathBuf::from("/tmp/jo-py-4");
        let py = std::path::Path::new("python3");
        let c = caged_python_open(Cage::Bwrap, py, &d, &[], &[], false).unwrap();
        let a = args_of(&c);
        for p in ["/media", "/mnt", "/var/tmp"] {
            let present = std::path::Path::new(p).is_dir();
            let hidden = a.windows(2).any(|w| w[0] == "--tmpfs" && w[1] == p);
            assert_eq!(hidden, present, "{p}: {a:?}");
        }
        if std::path::Path::new("/mnt").is_dir() {
            // A folder under /mnt (any existing one) stays usable as a bind
            if let Some(sub) = std::fs::read_dir("/mnt")
                .ok()
                .and_then(|r| r.flatten().map(|e| e.path()).find(|p| p.is_dir()))
            {
                let c = caged_python_open(Cage::Bwrap, py, &d, &[], std::slice::from_ref(&sub), false)
                    .unwrap();
                let a = args_of(&c);
                let t = a.iter().position(|x| x == "/mnt").unwrap();
                let s = sub.to_string_lossy().to_string();
                let b = a.iter().position(|x| *x == s).unwrap();
                assert!(t < b, "{a:?}");
            }
        }
    }

    /// Runs `prog args` in the sandbox and returns its stdout; None when the
    /// sandbox cannot start on this machine.
    fn run_caged(
        prog: &str,
        args: &[&str],
        rw: &[PathBuf],
        envs: &[(&str, &str)],
    ) -> Option<String> {
        if !cage_works() {
            eprintln!("no sandbox on this machine - skipped");
            return None;
        }
        let dir = std::env::temp_dir();
        let mut c =
            caged_python_open(cage_kind(), std::path::Path::new(prog), &dir, &[], rw, false)?;
        c.args(args);
        for (k, v) in envs {
            c.env(k, v);
        }
        let o = c.output().ok()?;
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        Some(String::from_utf8_lossy(&o.stdout).to_string())
    }

    #[test]
    fn the_sandbox_passes_only_the_allow_list() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if !cage_works() {
            eprintln!("no sandbox on this machine - skipped");
            return;
        }
        unsafe { std::env::set_var("OW_TEST_SECRET_KEY", "x") };
        let xdg = std::env::var_os("XDG_RUNTIME_DIR");
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", "/run/user/1") };
        let out = run_caged("/usr/bin/env", &[], &[], &[("OFFICEWORK_BINDER", "/some/where")]);
        unsafe { std::env::remove_var("OW_TEST_SECRET_KEY") };
        match xdg {
            Some(v) => unsafe { std::env::set_var("XDG_RUNTIME_DIR", v) },
            None => unsafe { std::env::remove_var("XDG_RUNTIME_DIR") },
        }
        let out = out.unwrap();
        assert!(!out.contains("OW_TEST_SECRET_KEY"), "{out}");
        if std::env::var_os("PATH").is_some() {
            assert!(out.lines().any(|l| l.starts_with("PATH=")), "{out}");
        }
        assert!(out.contains("OFFICEWORK_BINDER=/some/where"), "{out}");
        assert!(!out.contains("XDG_RUNTIME_DIR"), "{out}");
        assert!(out.lines().any(|l| l == "HOME=/tmp"), "{out}");
    }

    #[test]
    fn the_sandbox_hides_run_but_shows_a_listed_folder() {
        if !cage_works() {
            eprintln!("no sandbox on this machine - skipped");
            return;
        }
        let out = run_caged("/bin/ls", &["-A", "/run"], &[], &[]).unwrap();
        assert_eq!(out.trim(), "", "/run is not empty: {out}");
        let sub = private_tmp().join(format!("aiseed-office-cage-test-{}", std::process::id()));
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("a.txt"), "hi").unwrap();
        let s = sub.to_string_lossy().to_string();
        let out = run_caged(
            "/bin/sh",
            &["-c", &format!("cat '{s}/a.txt' && echo w > '{s}/b.txt' && echo ok")],
            std::slice::from_ref(&sub),
            &[],
        );
        let written = sub.join("b.txt").exists();
        let _ = std::fs::remove_dir_all(&sub);
        let out = out.unwrap();
        assert!(out.contains("hi") && out.contains("ok"), "{out}");
        assert!(written, "the listed folder is not writable");
    }

    #[test]
    fn the_sandbox_has_its_own_process_list() {
        if !cage_works() {
            eprintln!("no sandbox on this machine - skipped");
            return;
        }
        let out = run_caged("/bin/ls", &["/proc"], &[], &[]).unwrap();
        let pids: Vec<u32> = out.lines().filter_map(|l| l.parse().ok()).collect();
        assert!(!pids.contains(&std::process::id()), "host PID visible: {pids:?}");
        assert!(pids.len() <= 5, "too many processes visible: {pids:?}");
        let comm = run_caged("/bin/cat", &["/proc/1/comm"], &[], &[]).unwrap();
        assert_eq!(comm.trim(), "bwrap");
    }

    #[test]
    fn binder_pth_targets_are_shown_only_inside_the_binder() {
        let d = std::fs::canonicalize(private_tmp()).unwrap().join("pth-test");
        let _ = std::fs::remove_dir_all(&d);
        let sp = d.join(".venv/lib/python3.99/site-packages");
        std::fs::create_dir_all(&sp).unwrap();
        let inside = d.join("src-inside");
        let outside = std::fs::canonicalize(private_tmp()).unwrap().join("pth-test-outside");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(
            sp.join("x.pth"),
            format!("{}\n{}\n", inside.display(), outside.display()),
        )
        .unwrap();
        super::trust::trust_in_memory(&d);
        let (ro, _) = binder_binds(std::path::Path::new("/nonexistent/bin/python"), Some(&d), true);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&outside);
        assert!(ro.contains(&inside), "{ro:?}");
        assert!(!ro.contains(&outside), "{ro:?}");
    }

    /// 組めない種類は試すまでもなく偽
    #[test]
    fn probing_no_cage_is_false() {
        assert!(!probe_cage(Cage::None));
    }

    #[test]
    fn flatpak_sandbox_uses_the_official_nested_api() {
        // Flatpak の中では bwrap の入れ子が動かない — flatpak-spawn --sandbox
        let d = PathBuf::from("/x/sandbox/jo-udf-9");
        let py = std::path::Path::new("python3");
        let c = caged_python_with(Cage::Flatpak, py, &d, &[], false).unwrap();
        let a = args_of(&c);
        assert_eq!(a[0], "flatpak-spawn");
        assert!(a.contains(&"--sandbox".into()), "{a:?}");
        assert!(
            a.contains(&"--sandbox-expose=jo-udf-9".into()),
            "作業場が expose されていない: {a:?}"
        );
        assert!(a.contains(&"--no-network".into()), "網が切れていない: {a:?}");
        assert!(!args_of(&caged_python_with(Cage::Flatpak, py, &d, &[], true).unwrap())
            .contains(&"--no-network".into()));
        // Only the allow-list and what the caller adds are in the environment of the sandbox
        let env = a.iter().position(|x| x == "/usr/bin/env").unwrap();
        assert_eq!((&a[env - 1], &a[env + 1]), (&"--".to_string(), &"-i".to_string()));
        assert_eq!(a.last().unwrap(), "python3");
        for kv in &a[env + 2..a.len() - 1] {
            let k = kv.split('=').next().unwrap();
            assert!(CAGE_ENV.contains(&k) || k.starts_with("LC_") || k == "HOME", "{k}");
        }
        let mut c = c;
        c.env("OFFICEWORK_BINDER", "/x/a b").arg("m.py");
        let a = args_of(&with_env_inside(&c).unwrap());
        assert_eq!(a[a.len() - 3..], ["OFFICEWORK_BINDER=/x/a b", "python3", "m.py"]);
        assert!(with_env_inside(std::process::Command::new("python3").arg("-i")).is_none());
        // サンドボックスが組めなければ None(「実行しない」と言うのは呼ぶ側)
        assert!(caged_python_with(Cage::None, py, &d, &[], false).is_none());
    }

    #[test]
    fn def_name_counted_only_at_column_zero() {
        let src = "def 集計(r):\n    def _中(x):\n        pass\ndef _隠し(x):\n    pass\ndef 倍(x): ...\n";
        assert_eq!(def_names(src), vec!["集計", "倍"]);
    }

    #[test]
    fn ribbon_declaration_read_without_running() {
        let src = "リボン = {\"札\": \"月次の締め\", \"絵\": \"py-list\"}\n\nprint(1)\n";
        let kv = decl_dict(src).unwrap();
        assert_eq!(kv, vec![("札".into(), "月次の締め".into()), ("絵".into(), "py-list".into())]);
        // 英語の綴りと ' の引用も受ける
        let en = "ribbon = {'label': 'Month end', 'tab': 'マクロ'}\n";
        assert_eq!(
            decl_dict(en).unwrap(),
            vec![("label".into(), "Month end".into()), ("tab".into(), "マクロ".into())]
        );
        // Not the one in a comment; a `}`, a `#` and a quote may stand in a value
        let odd = "# リボン = {\"札\": \"古い\"}\nリボン = {\n  # \"札\": \"x\",\n  \"札\": \"a}b#\\\"c\\\"\",\n  'タブ': 'it\\'s',\n}\n";
        assert_eq!(decl_dict(odd).unwrap(), vec![("札".into(), "a}b#\"c\"".into()), ("タブ".into(), "it's".into())]);
        assert!(decl_dict("リボン = {\"札\": \"x\"").is_none(), "no end");
        // 名乗りが無ければ None(置き忘れをボタンにしない)
        assert!(decl_dict("def 走る():\n    pass\n").is_none());
        // 名前の一部が「リボン」で終わるだけの変数は拾わない
        assert!(decl_dict("横リボン = {\"札\": \"x\"}\n").is_some());
        assert!(decl_dict("設定 = {\"札\": \"x\"}\n").is_none());
    }

    fn ribbon_found(tag: &str, files: &[(&str, &str)]) -> (std::path::PathBuf, entry::Found) {
        let d = std::env::temp_dir().join(format!("owtest-ribbon-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("macros")).unwrap();
        let mut toml = String::from("[project.entry-points.\"officework.ribbon\"]\n");
        for (name, src) in files {
            std::fs::write(d.join(format!("macros/{name}.py")), src).unwrap();
            toml.push_str(&format!("\"{name}\" = \"macros.{name}:main\"\n"));
        }
        std::fs::write(d.join("pyproject.toml"), toml).unwrap();
        let f = entry::discover(Some(&d), &[]);
        (d, f)
    }

    #[test]
    fn ribbon_declaration_gets_defaults() {
        let (d, f) = ribbon_found(
            "def",
            &[("締め", "リボン = {\"札\": \"月次の締め\"}\n"), ("名乗らない", "def main():\n    pass\n")],
        );
        let v = ribbon_decls(&f);
        assert_eq!(v.len(), 2, "every officework.ribbon entry is a button now");
        assert_eq!(v[0].name, "締め");
        assert_eq!(v[0].label, "月次の締め");
        assert_eq!(v[0].tab, "Plugins", "the tab is Plugins unless the file says otherwise");
        assert_eq!(v[0].icon, "", "アイコンは空 — 既定に落とすのは呼ぶ側(icons を知らない)");
        assert_eq!(v[1].label, "名乗らない", "without the dict the label is the entry name");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ribbon_declaration_reads_both_new_and_old_keys() {
        // 「札・絵・段」は普通の言葉ではないので「ラベル・アイコン・タブ」に
        // 言い換えました(2026-08-21)。**既に書いた .py が動かなくなると
        // 困る**ので、古いキーも読み続けます
        let (d, f) = ribbon_found(
            "keys",
            &[
                ("新しい", "リボン = {\"ラベル\": \"月次\", \"アイコン\": \"py-run\", \"タブ\": \"経理\"}\n"),
                ("古い", "リボン = {\"札\": \"年次\", \"絵\": \"py-list\", \"段\": \"経理\"}\n"),
                ("英語", "リボン = {\"label\": \"Monthly\", \"icon\": \"py-run\", \"tab\": \"Books\"}\n"),
            ],
        );
        let seen: Vec<_> = ribbon_decls(&f)
            .iter()
            .map(|r| (r.label.clone(), r.icon.clone(), r.tab.clone()))
            .collect();
        let want: Vec<(String, String, String)> = [
            ("月次", "py-run", "経理"),
            ("年次", "py-list", "経理"),
            ("Monthly", "py-run", "Books"),
        ]
        .iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect();
        assert_eq!(seen, want, "3つの書き方が同じように読めます");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_folder_venv_wins() {
        // The `.venv` of the open folder comes first among the venvs, as in an
        // editor, so JupyterLab, the editor and aiseed-office use the same Python.
        // Only a trusted folder counts (docs/design/safety.ja.adoc, decision 2).
        let _g = super::WORKDIR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("owtest-workdir-{}", std::process::id()));
        let bin = if cfg!(windows) { d.join(".venv/Scripts") } else { d.join(".venv/bin") };
        std::fs::create_dir_all(&bin).unwrap();
        let py = if cfg!(windows) { bin.join("python.exe") } else { bin.join("python") };
        std::fs::write(&py, b"").unwrap();

        // Before the folder is told, it is not looked at
        super::set_work_dir(None);
        assert_ne!(super::find_python(), py, "looked at a folder that was not given");

        // Given but not trusted: still not used, and not listed as a candidate
        super::set_work_dir(Some(d.clone()));
        assert_ne!(super::find_python(), py, "used the .venv of an untrusted folder");
        assert!(!super::python_candidates().contains(&py));

        // Trusted: the strongest
        super::trust::trust_in_memory(&d);
        assert_eq!(super::find_python(), py, "did not use the .venv of a trusted folder");
        assert!(super::python_candidates().contains(&py));

        super::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_sandbox_shows_the_venv_of_a_trusted_folder_only() {
        let d = std::env::temp_dir().join(format!("owtest-binds-{}", std::process::id()));
        std::fs::create_dir_all(d.join(".venv")).unwrap();
        let venv = std::fs::canonicalize(d.join(".venv")).unwrap();
        let py = std::path::Path::new("/nonexistent/bin/python");
        let (ro, rw) = super::binder_binds(py, Some(&d), true);
        assert!(!ro.contains(&venv), "an untrusted .venv is shown");
        assert!(rw.contains(&std::fs::canonicalize(&d).unwrap()), "the folder itself is a data place");
        super::trust::trust_in_memory(&d);
        let (ro, _) = super::binder_binds(py, Some(&d), true);
        assert!(ro.contains(&venv), "a trusted .venv is not shown");
        // The places a `.pth` names outside the folder are not shown, whatever the venv is called
        #[cfg(unix)]
        for name in [".venv", "venv", ".env"] {
            let site = d.join(name).join("lib/python3.14/site-packages");
            std::fs::create_dir_all(&site).unwrap();
            std::fs::create_dir_all(d.join("inside")).unwrap();
            let inside = std::fs::canonicalize(d.join("inside")).unwrap();
            std::fs::write(site.join("a.pth"), format!("/usr/share\n{}\n", inside.display())).unwrap();
            let (ro, _) = super::binder_binds(&d.join(name).join("bin/python"), Some(&d), true);
            assert!(ro.contains(&inside), "{name}: {ro:?}");
            assert!(!ro.contains(&PathBuf::from("/usr/share")), "{name}: {ro:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A program left behind keeps the pipes of the run open: the run ends all the same. An
    /// endless output does not fill the memory.
    #[cfg(unix)]
    #[test]
    fn a_run_ends_when_a_program_is_left_behind() {
        let sh = |script: &str, secs| {
            let t = std::time::Instant::now();
            let r = super::run_with_timeout(std::process::Command::new("/bin/sh").args(["-c", script]), secs);
            (r, t.elapsed().as_secs())
        };
        let (r, took) = sh("sleep 30 & echo done", 20);
        assert_eq!(r.unwrap().1, "done\n");
        assert!(took < 15, "{took}");
        let (r, took) = sh("sleep 30 & sleep 30", 1);
        assert!(matches!(r, Err(super::RunErr::Timeout(1))) && took < 15, "{took}");
        let (r, _) = sh("head -c 70000000 /dev/zero; echo x >&2", 60);
        let (ok, out, err) = r.unwrap();
        assert!(ok && out.len() == super::LARGEST_OUTPUT && err == "x\n");
    }

    #[test]
    fn finds_the_cert_bundle_on_the_machine() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // A Python that is shipped bakes in its own path, so the side that runs
        // it tells it the machine's bundle (hit on 2026-08-14 with the sample
        // weather forecast)
        match super::ca_bundle() {
            Some(p) => assert!(p.exists(), "在ると言った物が無い: {}", p.display()),
            None => eprintln!("この機械には既知の置き場に証明書の束が無い(飛ばす)"),
        }
        // 既に指されていれば触らない(利用者の設定が勝つ)
        unsafe { std::env::set_var("SSL_CERT_FILE", "/tmp/わたしの束.pem") };
        assert!(super::py_env().is_empty(), "利用者の設定を上書きしている");
        unsafe { std::env::remove_var("SSL_CERT_FILE") };
    }

    /// 環境変数はプロセス全体で1つなので、それを書き換えるテストは
    /// **同時に走らせない**。下の2つは SSL_CERT_FILE を取り合っていて、
    /// 片方が設定して消す隙間にもう片方が子を起こすと、子には何も渡らない。
    /// 2026-08-17 に CI で落ちた(手元では 10 回に1回ほどしか出ない)
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn cert_path_passes_to_child_processes() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // **実際に子を起こして確かめる。** py_env を書いただけでは、
        // run_with_timeout が渡し忘れていても気づけない(2026-08-14 に
        // 見本の天気予報が https で落ちて分かった穴)
        let Some(bundle) = super::ca_bundle() else {
            eprintln!("この機械に証明書の束が無い — 飛ばす");
            return;
        };
        unsafe { std::env::remove_var("SSL_CERT_FILE") };
        let mut c = std::process::Command::new("python3");
        c.args(["-c", "import os; print(os.environ.get('SSL_CERT_FILE', 'なし'))"]);
        match super::run_with_timeout(&mut c, 10) {
            Ok((true, out, _)) => assert_eq!(
                out.trim(),
                bundle.display().to_string(),
                "子に証明書の道が渡っていない"
            ),
            Ok((false, _, e)) => panic!("python3 が落ちた: {e}"),
            Err(_) => eprintln!("python3 が無い — 飛ばす"),
        }
    }
}


#[cfg(test)]
mod userns_tests {
    /// **bwrap の言い分から「名前空間の制限」を見分ける**(2026-09-05)。
    ///
    /// 実機で出た字をそのまま入れます(この機械の素の unconfined で出た物)。
    /// 関係のない失敗まで拾うと、直し方の案内が嘘になります
    #[test]
    fn the_userns_refusal_is_told_apart_from_other_failures() {
        assert!(super::userns_blocked(
            "bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted\n"
        ));
        assert!(super::userns_blocked("bwrap: setting up uid map: Permission denied\n"));
        // 関係のない失敗
        assert!(!super::userns_blocked("Traceback (most recent call last):\n"));
        assert!(!super::userns_blocked("bwrap: execvp true: No such file or directory\n"));
        assert!(!super::userns_blocked(""));
    }
}
