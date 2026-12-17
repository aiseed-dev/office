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
                return Some(v.trim().trim_matches('"').to_string());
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
                out.push((name.to_string(), v.trim().trim_matches('"').to_string()));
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
    let cur = std::fs::read_to_string(&p).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let mut done = false;
    for line in cur.lines() {
        let t = line.trim();
        if !done && !t.starts_with('#') && !t.starts_with('[') {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim() == key {
                    lines.push(format!("{key} = \"{value}\""));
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
        lines.insert(at, format!("{key} = \"{value}\""));
    }
    let _ = std::fs::write(&p, lines.join("\n") + "\n");
}

/// リボンと文言の言語。実体は lang::i18n(1本道 — 表計算の関数や
/// 校正と同じ crate に置き、gpui を知らない層でも引けるように)
pub fn language() -> &'static str {
    lang::i18n::language()
}

#[cfg(test)]
mod tests {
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
