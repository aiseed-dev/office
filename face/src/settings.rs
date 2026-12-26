//! The settings file, `settings.toml` in the settings folder (next to `recent` and `sign.key`).
//!
//! The order of priority is environment variable, then settings.toml, then the
//! default. writer and calc share one file.
//!
//! Only plain `key = "value"` lines are read. Sections such as `[writer]` are
//! skipped, and no dependency is added because the full TOML grammar is not
//! needed here.
//!
//! ```toml
//! language = "en"   # the language of the ribbon: ja (default) or en
//! ```

use std::path::PathBuf;

/// 設定の置き場そのもの。**利用者の標準テンプレートもここ**です
/// (2026-08-26 発注者「ユーザーとしての標準設定は、HOME/~.config/
/// ディレクトリにおく」)。
pub fn dir() -> PathBuf {
    lang::config_dir()
}

/// settings.toml の置き場(recent・sign.key の隣)
pub fn path() -> PathBuf {
    lang::config_dir().join("settings.toml")
}

/// settings.toml から素朴に1つの鍵を読む(`key = "value"` の行)
pub fn get(key: &str) -> Option<String> {
    let s = std::fs::read_to_string(path()).ok()?;
    for line in s.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                return Some(unquoted(v));
            }
        }
    }
    None
}

/// 前置きで始まる鍵を全部読む(`key.bold = "ctrl-b"` の類)。
/// 返りは(前置きを剥いだ名前, 値)。並びはファイルの上から順
pub fn get_prefixed(prefix: &str) -> Vec<(String, String)> {
    let Ok(s) = std::fs::read_to_string(path()) else { return Vec::new() };
    let mut out = Vec::new();
    for line in s.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if let Some(name) = k.trim().strip_prefix(prefix) {
                out.push((name.to_string(), unquoted(v)));
            }
        }
    }
    out
}

/// Writes one key to settings.toml. The other lines are kept; the line is added if the key is missing.
pub fn set(key: &str, value: &str) {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let entry = format!("{key} = {}", quoted(value));
    let cur = match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        // A file that is there and cannot be read is not replaced by one line
        Err(e) => return eprintln!("{}: {e}", p.display()),
    };
    let mut lines: Vec<String> = Vec::new();
    let mut done = false;
    for line in cur.lines() {
        let t = line.trim();
        if !done && !t.starts_with('#') && !t.starts_with('[') {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim() == key {
                    lines.push(entry.clone());
                    done = true;
                    continue;
                }
            }
        }
        lines.push(line.to_string());
    }
    if !done {
        // Insert before the first section such as [writer]. Appending at the end
        // would make the key belong to that section
        let at = lines
            .iter()
            .position(|l| l.trim_start().starts_with('['))
            .unwrap_or(lines.len());
        lines.insert(at, entry);
    }
    if let Err(e) = write_whole(&p, &(lines.join("\n") + "\n")) {
        eprintln!("{}: {e}", p.display());
    }
}

/// A value as it stands in the file. A name with `"` in it is written in the quotes of TOML
/// that take every letter as it is; a line break, which one line cannot hold, becomes a blank.
/// Everything else is written in `"`, also with a backslash in it (the path of a folder on
/// Windows), as every version of the app has read it.
fn quoted(value: &str) -> String {
    let v: String = value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    match (v.contains('"'), v.contains('\'')) {
        (false, _) => format!("\"{v}\""),
        (true, false) => format!("'{v}'"),
        (true, true) => format!("'''{v}'''"),
    }
}

/// The value of a line, without the quotes of [`quoted`].
fn unquoted(v: &str) -> String {
    let v = v.trim();
    for q in ["'''", "'"] {
        if let Some(x) = v.strip_prefix(q).and_then(|x| x.strip_suffix(q)) {
            return x.to_string();
        }
    }
    v.trim_matches('"').to_string()
}

/// Writes a small file of the settings folder beside its place and renames it, so that a full
/// disk or a crash leaves the old one whole. A link in the place stays a link.
pub fn write_whole(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let to = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = to.with_file_name(format!(".{name}.{}.{n}.saving", std::process::id()));
    let r = std::fs::write(&tmp, text).and_then(|()| {
        if let Ok(m) = std::fs::metadata(&to) {
            std::fs::set_permissions(&tmp, m.permissions())?;
        }
        std::fs::rename(&tmp, &to)
    });
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// リボンと文言の言語。実体は lang::i18n(1本道 — 表計算の関数や
/// 校正と同じ crate に置き、gpui を知らない層でも引けるように)
pub fn language() -> &'static str {
    lang::i18n::language()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_value_comes_back_as_it_was_written() {
        for v in ["", "ja", "C:\\new\\table", "花子 \"H\"", "it's", "a \"b\" 'c'", "/home/a b/[x]=#1"] {
            assert_eq!(super::unquoted(&super::quoted(v)), v);
        }
        // One line stays one line, so that a value cannot add a setting
        assert_eq!(super::quoted("a\nlanguage = \"en\""), "'a language = \"en\"'");
        // As older versions wrote it
        assert_eq!(super::unquoted(" \"C:\\new\" "), "C:\\new");
    }

    #[test]
    fn a_small_file_is_replaced_whole_and_a_link_stays() {
        let d = std::env::temp_dir().join(format!("face-whole-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("a.txt");
        super::write_whole(&f, "1").unwrap();
        super::write_whole(&f, "2").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "2");
        #[cfg(unix)]
        {
            let l = d.join("link.txt");
            std::os::unix::fs::symlink(&f, &l).unwrap();
            super::write_whole(&l, "3").unwrap();
            assert!(std::fs::symlink_metadata(&l).unwrap().file_type().is_symlink());
            assert_eq!(std::fs::read_to_string(&f).unwrap(), "3");
            std::fs::remove_file(&l).unwrap();
        }
        // Nothing is left beside it, also when the place cannot be written
        assert!(super::write_whole(&d.join("no/b.txt"), "x").is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// **言語を替えると、リボンの表も替わる。**
    ///
    /// 前はここで `OFFICE_LANG` を立てて `language()` を呼び、*この試験
    /// プロセスで最初に呼ぶのがここである*ことに頼っていました。だから
    /// `tabs.rs` の4本は `#[ignore]` を付けて単独で回すことになっていました。
    ///
    /// いまは `set_language` がいつ呼んでも効くので(2026-08-19 の決め)、
    /// 順番に頼らずに書けます。環境変数から決める所そのものは
    /// `lang::i18n` の「言語の決め方」で検べています — 控えを直に触れる
    /// のはあちらだけなので、置き場を分けました。
    ///
    /// **必ず ja に戻します。** 戻さないと、後から走る試験が別の言語で
    /// 表を引いて落ちます。
    #[test]
    fn changing_the_language_changes_the_ribbon_words() {
        // **言語は処理系に1つ。** 読む試験と並ぶと崩れるので錠を取ります
        let _lang = lang::i18n::lang_lock();
        assert!(lang::i18n::set_language("en"));
        assert_eq!(super::language(), "en");
        assert_eq!(crate::ribbon::writer_tabs()[1].name, "Home");
        assert_eq!(crate::ribbon::calc_tabs()[1].name, "Home");

        assert!(lang::i18n::set_language("ja"));
        assert_eq!(crate::ribbon::writer_tabs()[1].name, "ホーム");
        assert_eq!(crate::ribbon::calc_tabs()[1].name, "ホーム");
        // **日本語に戻してから放します** — 錠を放した後に他が読みます
        assert!(lang::i18n::set_language("ja"));
    }
}
