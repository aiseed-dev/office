//! 壊さない保存。
//!
//! `File::create(既存の道)` は**書く前に元を空にする**。途中で失敗すると
//! (ディスク満杯・停電)、利用者の元の書類が消えて戻らない。
//!
//! だから隣に書いてから、名前の付け替えで入れ替える。
//! 付け替え(rename)は同じファイルシステムの中では原子的 —
//! 「元のまま」か「新しい中身」のどちらかしか起きない。

use std::path::Path;

/// Writes `bytes` to `path` the same way: a failure leaves the old file whole.
pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    save(path, |mut f| {
        use std::io::Write as _;
        f.write_all(bytes).map_err(|e| e.to_string())
    })
}

/// `write` が途中で失敗しても、`path` の元の中身は無事。
pub fn save<F>(path: &Path, write: F) -> Result<(), String>
where
    F: FnOnce(std::fs::File) -> Result<(), String>,
{
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "out".into());
    let tmp = path.with_file_name(format!(".{name}.saving"));

    // Never follow or reuse an entry that already sits at the temporary name:
    // remove it first (a symlink is removed itself, not its target), then
    // create the file exclusively.
    match std::fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("書けません: {e}")),
    }
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("書けません: {e}"))?;
    // Keep the permission bits of an existing regular file (a 0600 document
    // must not become 0644). This is done before the content is written, so
    // the content is never in a file that is wider than the document.
    #[cfg(unix)]
    if let Ok(m) = std::fs::metadata(path) {
        if m.is_file() {
            let _ = std::fs::set_permissions(&tmp, m.permissions());
        }
    }
    if let Err(e) = write(f) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    // 中身をディスクへ落としてから入れ替える(できなくても続ける)
    if let Ok(f) = std::fs::File::open(&tmp) {
        let _ = f.sync_all();
    }
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) if cfg!(windows) && path.exists() => {
            // **Windows の rename は既存の上には置けない**(POSIX と違う —
            // 2026-08-13 の Windows CI で発覚。ここが効かないと保存が丸ごと
            // 失敗する)。元を .old に除けてから入れ替える。途中で落ちても
            // (1) .old に元が丸ごと (2) .saving に新しい中身が丸ごと 残る —
            // 「元のままか新しい中身か」より一段弱いが、**中身が消える形は無い**
            let bak = path.with_file_name(format!(".{name}.old"));
            let _ = std::fs::remove_file(&bak);
            if let Err(e2) = std::fs::rename(path, &bak) {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("入れ替えできません: {e} / 元を除けられません: {e2}"));
            }
            match std::fs::rename(&tmp, path) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&bak);
                    Ok(())
                }
                Err(e2) => {
                    // 元へ戻す。戻せたら書きかけは消す。戻せなかったら
                    // **両方とも残す**(.old が元・.saving が新 — 消さない)
                    if std::fs::rename(&bak, path).is_ok() {
                        let _ = std::fs::remove_file(&tmp);
                    }
                    Err(format!("入れ替えできません: {e2}"))
                }
            }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(format!("入れ替えできません: {e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_original_content_survives_a_failure() {
        let dir = std::env::temp_dir().join(format!("office-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("大事な書類.docx");
        std::fs::write(&p, b"original").unwrap();

        // 書きかけで失敗する保存
        let r = save(&p, |mut f| {
            use std::io::Write;
            f.write_all(b"partial").unwrap();
            Err("ディスクが一杯(のつもり)".into())
        });
        assert!(r.is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"original", "元の書類が壊れた");
        // 書きかけの残骸も無い
        assert!(!dir.join(".大事な書類.docx.saving").exists(), "残骸が残った");

        // 成功すれば入れ替わる
        save(&p, |mut f| {
            use std::io::Write;
            f.write_all(b"new content").map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new content");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    fn unique_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("office-atomic-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_at_the_temporary_name_is_not_followed() {
        let dir = unique_dir("symlink");
        let other = dir.join("other.txt");
        std::fs::write(&other, b"untouched").unwrap();
        let target = dir.join("x");
        std::fs::write(&target, b"old").unwrap();
        std::os::unix::fs::symlink(&other, dir.join(".x.saving")).unwrap();

        save(&target, |mut f| {
            use std::io::Write;
            f.write_all(b"new").map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(std::fs::read(&other).unwrap(), b"untouched");
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_permission_bits_of_the_target_are_kept() {
        use std::os::unix::fs::PermissionsExt;
        let dir = unique_dir("mode");
        let target = dir.join("secret.docx");
        std::fs::write(&target, b"old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();

        save(&target, |mut f| {
            use std::io::Write;
            f.write_all(b"new").map_err(|e| e.to_string())
        })
        .unwrap();
        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_keeps_the_old_file_when_the_folder_cannot_be_written() {
        let dir = std::env::temp_dir().join(format!("office-atomic-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.adoc");
        write(&p, b"old").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"old");
        write(&p, b"new").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
        // The folder is gone: an error, and nothing is made
        let gone = dir.join("missing").join("a.adoc");
        assert!(write(&gone, b"x").is_err());
        assert!(!dir.join("missing").exists());
        // A folder that takes no new file (no permission): the old file stays whole
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            let r = write(&p, b"third");
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            // A user that may write anywhere (root) succeeds: only the failure case is checked
            if r.is_err() {
                assert_eq!(std::fs::read(&p).unwrap(), b"new");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
