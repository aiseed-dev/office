//! **最近使ったファイル — 1つの一覧**(統合の段8。2026-08-19 発注者
//! 「最近使った物・新規・言語などの設定は1箇所になる」)。
//!
//! 前は `recent-writer.txt` と `recent-calc.txt` に分かれていました。
//! 中身は**同じコードの写し**(ファイル名だけ違う)で、しかも使う人から見ると
//! *ファイルはファイル*です。「昨日さわった売上台帳」を探すときに、
//! 表の一覧と文書の一覧のどちらを見るかを考えさせる理由がありません。
//!
//! 置き場は `~/.config/aiseed-office/recent.txt`。新しい順に 12 件まで。

use std::path::{Path, PathBuf};

/// 覚えておく数。
const CAP: usize = 12;

/// 置き場。
pub fn path() -> PathBuf {
    config_dir_of().join("recent.txt")
}

/// 設定の置き場。**試験は `at` 付きの関数を直に呼ぶ**ので、ここは本番だけ。
fn config_dir_of() -> PathBuf {
    lang::config_dir()
}

/// 使ったと控える。**同じ物は上に上げ直します**(二重に並べない)。
pub fn note(p: &Path) {
    note_at(&config_dir_of(), p)
}

/// 置き場を指して控える。**試験はこちらを呼びます** — `$HOME` を書き換える
/// 試験は、並べて走らせると他の試験を壊します(2026-08-20 に実際に壊した)。
pub fn note_at(dir: &Path, p: &Path) {
    let rf = dir.join("recent.txt");
    if let Some(dir) = rf.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut list = read_list(&rf);
    let me = clean(p).to_string_lossy().to_string();
    // Entries written by older versions may hold `..` or a symlink: compare them cleaned
    list.retain(|x| clean(Path::new(x)) != Path::new(&me));
    list.insert(0, me);
    list.truncate(CAP);
    let _ = crate::settings::write_whole(&rf, &list.join("\n"));
}

/// 一覧(新しい順)。**いま在る物だけ**を返します — 消えたファイルを
/// 押させても開けません。
pub fn list() -> Vec<PathBuf> {
    list_at(&config_dir_of())
}

/// 置き場を指して読む(試験はこちら)。
pub fn list_at(dir: &Path) -> Vec<PathBuf> {
    inherit(dir);
    let mut out: Vec<PathBuf> = Vec::new();
    for l in read_list(&dir.join("recent.txt")) {
        let p = clean(Path::new(&l));
        // Entries that become equal after cleaning are listed once, at the newer place
        if p.exists() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// The path as it is stored and shown: absolute, with no `.` or `..` and no symlink. A file
/// that does not exist cannot be resolved by the file system, so its folder is resolved when
/// that exists, and `..` is folded away by reading the path alone otherwise.
pub fn clean(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    let lexical = lexical_clean(p);
    if let (Some(dir), Some(name)) = (lexical.parent(), lexical.file_name()) {
        if let Ok(d) = std::fs::canonicalize(dir) {
            return d.join(name);
        }
    }
    lexical
}

fn lexical_clean(p: &Path) -> PathBuf {
    use std::path::Component;
    let abs = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().map(|d| d.join(p)).unwrap_or_else(|_| p.to_path_buf()) };
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn read_list(p: &Path) -> Vec<String> {
    std::fs::read_to_string(p)
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

/// **前の版から上げた人の控えを1回だけ拾う。**
///
/// `recent.txt` がまだ無いときだけ、writer と calc の古い控えを混ぜます。
/// *使っていた履歴を無かったことにしない*ためです。2回目からは
/// `recent.txt` が在るので、ここは通りません。
///
/// 混ぜる順は**writer が先、calc が後**の交互ではなく、そのまま繋いで
/// 重複だけ落とします。どちらが新しいかを比べる材料が無いので、
/// **順を作り話しない** — 使えば自然に上へ上がります。
fn inherit(dir: &Path) {
    let rf = dir.join("recent.txt");
    if rf.exists() {
        return;
    }
    let mut mixed: Vec<String> = Vec::new();
    for old_of in ["recent-writer.txt", "recent-calc.txt"] {
        for l in read_list(&dir.join(old_of)) {
            if !mixed.contains(&l) {
                mixed.push(l);
            }
        }
    }
    if mixed.is_empty() {
        return;
    }
    mixed.truncate(CAP);
    if let Some(dir) = rf.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = crate::settings::write_whole(&rf, &mixed.join("\n"));
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;

    /// **`$HOME` を書き換えない。** 書き換える試験は、並べて走らせると
    /// 他の試験を壊します(2026-08-20 に実際に壊した)。置き場を引数で渡す
    /// `note_at` / `list_at` を呼びます
    fn test_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("face-recent-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // Stored paths are canonical, so compare with the canonical folder
        std::fs::canonicalize(&d).unwrap()
    }

    /// A path with `..` or through a symlink is stored and listed by its real path, and the
    /// entries that become equal are listed once
    #[test]
    fn paths_are_stored_and_listed_clean() {
        let d = test_dir("clean");
        let real = d.join("real");
        std::fs::create_dir_all(real.join("sub")).unwrap();
        let f = real.join("a.adoc");
        std::fs::write(&f, "= a\n").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real, d.join("link")).unwrap();
            note_at(&d, &d.join("link/a.adoc"));
        }
        note_at(&d, &real.join("sub/../a.adoc"));
        assert_eq!(list_at(&d), vec![f.clone()]);
        assert_eq!(std::fs::read_to_string(d.join("recent.txt")).unwrap(), f.display().to_string());
        // Old entries written by an earlier version are cleaned when read
        let old = format!("{}\n{}\n{}", real.join("sub/../a.adoc").display(), d.join("link/a.adoc").display(), d.join("real/./a.adoc").display());
        std::fs::write(d.join("recent.txt"), old).unwrap();
        assert_eq!(list_at(&d), vec![f.clone()]);
        // A file that does not exist is cleaned without the file system
        assert_eq!(clean(&real.join("sub/../none.adoc")), real.join("none.adoc"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn newest_first_and_no_duplicates() {
        let d = test_dir("順");
        let a = d.join("a.adoc");
        let b = d.join("b.sheet.adoc");
        std::fs::write(&a, "= a\n").unwrap();
        std::fs::write(&b, "= b\n").unwrap();
        note_at(&d, &a);
        note_at(&d, &b);
        note_at(&d, &a); // もう一度 a → 上に上がる。二重にはならない
        let v = list_at(&d);
        assert_eq!(v, vec![a.clone(), b.clone()], "{v:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_files_are_not_listed() {
        let d = test_dir("消えた");
        let a = d.join("a.adoc");
        std::fs::write(&a, "= a\n").unwrap();
        note_at(&d, &a);
        note_at(&d, &d.join("無い.adoc"));
        assert_eq!(list_at(&d), vec![a.clone()]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// **前の版の2つの控えを1回だけ拾う**(使っていた履歴を捨てない)
    #[test]
    fn inherits_the_older_record() {
        let d = test_dir("引き継ぎ");
        let w = d.join("文書.adoc");
        let c = d.join("表.sheet.adoc");
        std::fs::write(&w, "= w\n").unwrap();
        std::fs::write(&c, "= c\n").unwrap();
        std::fs::write(d.join("recent-writer.txt"), w.display().to_string()).unwrap();
        std::fs::write(d.join("recent-calc.txt"), c.display().to_string()).unwrap();
        let v = list_at(&d);
        assert!(v.contains(&w) && v.contains(&c), "両方を拾えていない: {v:?}");
        // 2回目は新しい控えだけを見る(古い方を混ぜ直さない)
        note_at(&d, &w);
        assert_eq!(list_at(&d)[0], w);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cuts_at_the_cap() {
        let d = test_dir("上限");
        for i in 0..(CAP + 3) {
            let f = d.join(format!("{i}.adoc"));
            std::fs::write(&f, "x").unwrap();
            note_at(&d, &f);
        }
        assert_eq!(list_at(&d).len(), CAP);
        let _ = std::fs::remove_dir_all(&d);
    }
}
