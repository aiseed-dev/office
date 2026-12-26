//! The list of folders the user trusted (docs/design/safety.ja.adoc, decision 1).
//!
//! A folder is used as data (documents, files a macro writes) without trust.
//! It is used as code (its `pyproject.toml` declarations, its `.venv`, itself on
//! `sys.path`) only after the user trusted that exact folder once. A trusted
//! folder does not make its sub-folders trusted.
//!
//! The list lives in `<config_dir>/trusted_folders`, one canonical absolute path
//! per line. It is kept outside the folders so that a folder cannot mark itself
//! as trusted.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The in-memory list. `None` until the first use, when it is read from the file.
static STORE: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

fn store_path() -> PathBuf {
    crate::config_dir().join("trusted_folders")
}

fn read_file() -> HashSet<PathBuf> {
    let Ok(text) = std::fs::read_to_string(store_path()) else {
        return HashSet::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn with_store<R>(f: impl FnOnce(&mut HashSet<PathBuf>) -> R) -> R {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let set = g.get_or_insert_with(read_file);
    f(set)
}

/// Writes the list: to a temporary name in the same folder, then renamed over
/// the real file. On Unix the file is created with mode 0600.
fn write_file(set: &HashSet<PathBuf>) -> Result<(), String> {
    use std::io::Write;
    let path = store_path();
    let dir = path.parent().ok_or("no folder for the trust list")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut lines: Vec<String> = set
        .iter()
        .filter_map(|p| p.to_str().map(str::to_string))
        .collect();
    lines.sort();
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    let tmp = dir.join(format!("trusted_folders.tmp{}", std::process::id()));
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Whether this exact folder was trusted. A folder inside a trusted folder is
/// not trusted. Symbolic links are resolved first.
pub fn is_trusted(dir: &Path) -> bool {
    let Ok(c) = std::fs::canonicalize(dir) else {
        return false;
    };
    with_store(|s| s.contains(&c))
}

fn canonical_dir(dir: &Path) -> Result<PathBuf, String> {
    let c = std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !c.is_dir() {
        return Err(format!("{}: not a folder", c.display()));
    }
    if c.to_str().is_none() {
        return Err(format!("{}: the path is not valid UTF-8", c.display()));
    }
    // The list has one folder a line
    if c.to_str().is_some_and(|s| s.contains(['\n', '\r'])) {
        return Err(format!("{:?}: the path has a line break in it", c));
    }
    Ok(c)
}

/// Trusts this exact folder and writes the list.
pub fn trust(dir: &Path) -> Result<(), String> {
    let c = canonical_dir(dir)?;
    with_store(|s| {
        let new = s.insert(c.clone());
        // What could not be written is not trusted for the rest of the session either
        write_file(s).inspect_err(|_| {
            if new {
                s.remove(&c);
            }
        })
    })
}

/// Removes the trust of this exact folder and writes the list.
pub fn untrust(dir: &Path) -> Result<(), String> {
    // The folder may be gone; then only the spelling that was given can match.
    let c = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    with_store(|s| {
        s.remove(&c);
        write_file(s)
    })
}

/// The trusted folders, sorted.
pub fn list() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = with_store(|s| s.iter().cloned().collect());
    v.sort();
    v
}

/// Trusts the folder for this run only, without writing the list. For tests and
/// for callers that must not persist.
pub fn trust_in_memory(dir: &Path) {
    let c = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    with_store(|s| {
        s.insert(c);
    });
}

/// Whether the folder has something that makes it a code folder: a
/// `pyproject.toml`, or a virtual environment (`.venv`, `venv`, `.env`).
pub fn has_code(dir: &Path) -> bool {
    dir.join("pyproject.toml").exists()
        || [".venv", "venv", ".env"].iter().any(|n| dir.join(n).is_dir())
}

/// Whether the folder can be trusted without asking: it has no code
/// ([`has_code`]) and no file that Python would import or load ([`CODE`]), neither
/// at the top nor directly in a sub-folder: `import sub.name` finds it there with
/// and without an `__init__.py`. A folder that cannot be read is not clean.
pub fn clean_for_auto_trust(dir: &Path) -> bool {
    if has_code(dir) {
        return false;
    }
    let Some(all) = entries(dir) else { return false };
    all.iter().all(|p| {
        if p.is_dir() { entries(p).is_some_and(|sub| !sub.iter().any(|q| is_code(q))) } else { !is_code(p) }
    })
}

/// The endings of the files Python imports or loads
const CODE: [&str; 8] = ["py", "pyw", "pyc", "pyo", "so", "pyd", "dylib", "pth"];

fn is_code(p: &Path) -> bool {
    p.extension().and_then(|x| x.to_str()).is_some_and(|x| CODE.contains(&x.to_ascii_lowercase().as_str())) && !p.is_dir()
}

fn entries(dir: &Path) -> Option<Vec<PathBuf>> {
    std::fs::read_dir(dir).ok()?.map(|e| e.ok().map(|e| e.path())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("owtest-trust-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn only_the_exact_folder_is_trusted() {
        let d = scratch("exact");
        let child = d.join("child");
        std::fs::create_dir_all(&child).unwrap();
        assert!(!is_trusted(&d));
        trust_in_memory(&d);
        assert!(is_trusted(&d));
        assert!(!is_trusted(&child), "a sub-folder must not inherit the trust");
        #[cfg(unix)]
        {
            let link = std::env::temp_dir()
                .join(format!("owtest-trust-link-{}", std::process::id()));
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(&d, &link).unwrap();
            assert!(is_trusted(&link), "a link to a trusted folder resolves to it");
            let _ = std::fs::remove_file(&link);
        }
        assert!(!is_trusted(&d.join("missing")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_with_a_line_break_in_its_name_is_not_trusted() {
        let d = scratch("line").join("a\n");
        std::fs::create_dir_all(&d).unwrap();
        assert!(trust(&d).unwrap_err().contains("line break"));
        assert!(!is_trusted(&d));
        let _ = std::fs::remove_dir_all(d.parent().unwrap());
    }

    #[test]
    fn has_code_sees_pyproject_and_venvs() {
        let d = scratch("hascode");
        assert!(!has_code(&d));
        std::fs::write(d.join("pyproject.toml"), "").unwrap();
        assert!(has_code(&d));
        std::fs::remove_file(d.join("pyproject.toml")).unwrap();
        for n in [".venv", "venv", ".env"] {
            std::fs::create_dir_all(d.join(n)).unwrap();
            assert!(has_code(&d), "{n}");
            std::fs::remove_dir_all(d.join(n)).unwrap();
        }
        // A file named .env is not a virtual environment
        std::fs::write(d.join(".env"), "A=1").unwrap();
        assert!(!has_code(&d));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clean_for_auto_trust_rules() {
        let d = scratch("clean");
        std::fs::write(d.join("data.csv"), "a,b").unwrap();
        std::fs::create_dir_all(d.join("sub")).unwrap();
        assert!(clean_for_auto_trust(&d), "a plain data folder");
        std::fs::write(d.join("sub/__init__.py"), "").unwrap();
        assert!(!clean_for_auto_trust(&d), "a package at the top level");
        std::fs::remove_file(d.join("sub/__init__.py")).unwrap();
        assert!(clean_for_auto_trust(&d));
        for name in ["sub/tool.py", "sub/tool.so", "tool.pyw", "tool.dylib"] {
            std::fs::write(d.join(name), "").unwrap();
            assert!(!clean_for_auto_trust(&d), "{name}");
            std::fs::remove_file(d.join(name)).unwrap();
        }
        std::fs::write(d.join("json.py"), "").unwrap();
        assert!(!clean_for_auto_trust(&d), "a top-level .py file");
        std::fs::remove_file(d.join("json.py")).unwrap();
        std::fs::write(d.join("x.pth"), "").unwrap();
        assert!(!clean_for_auto_trust(&d), "a .pth file");
        std::fs::remove_file(d.join("x.pth")).unwrap();
        std::fs::write(d.join("pyproject.toml"), "").unwrap();
        assert!(!clean_for_auto_trust(&d), "has_code");
        assert!(!clean_for_auto_trust(&d.join("missing")), "unreadable");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_refused_folder_without_pyproject_is_reported_as_stopped() {
        let _g = crate::WORKDIR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = scratch("refused");
        std::fs::write(d.join("x.py"), "").unwrap();
        crate::set_work_dir(Some(d.clone()));
        // Nothing declared and nothing refused yet: no notice
        assert!(!has_code(&d));
        assert!(crate::stopped_work_dir().is_none());
        // Refused for a new macro: the notice can be shown
        assert!(matches!(crate::folder_for_new_macro(), Err(crate::NewMacroErr::Stopped(_))));
        assert_eq!(crate::stopped_work_dir(), Some(d.clone()));
        // Another folder is not affected
        let e = scratch("refused-other");
        crate::set_work_dir(Some(e.clone()));
        assert!(crate::stopped_work_dir().is_none());
        // Trusting the folder ends it
        crate::set_work_dir(Some(d.clone()));
        trust_in_memory(&d);
        assert!(crate::stopped_work_dir().is_none());
        crate::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&e);
    }

    #[test]
    fn the_folder_for_a_new_macro() {
        // Takes the lock of the tests that set the open folder. The clean case
        // writes the trust list: a test binary has a HOME of its own
        // (book::lang::home), so the real list is not touched.
        let _g = crate::WORKDIR_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::set_work_dir(None);
        assert!(matches!(crate::folder_for_new_macro(), Err(crate::NewMacroErr::NoFolder)));

        // Stopped: has a pyproject.toml, not trusted
        let s = scratch("stopped");
        std::fs::write(s.join("pyproject.toml"), "").unwrap();
        crate::set_work_dir(Some(s.clone()));
        assert!(matches!(
            crate::folder_for_new_macro(),
            Err(crate::NewMacroErr::Stopped(_))
        ));
        assert_eq!(crate::stopped_work_dir(), Some(s.clone()));
        assert!(!is_trusted(&s), "asking must not trust");
        assert!(crate::trusted_work_dir().is_none());

        // Trusted already
        trust_in_memory(&s);
        assert_eq!(crate::folder_for_new_macro().ok(), Some(s.clone()));
        assert!(crate::stopped_work_dir().is_none());
        assert_eq!(crate::trusted_work_dir(), Some(s.clone()));

        // Clean: trusted on the spot
        let c = scratch("clean-new");
        std::fs::write(c.join("data.csv"), "a").unwrap();
        crate::set_work_dir(Some(c.clone()));
        assert!(!is_trusted(&c));
        assert_eq!(crate::folder_for_new_macro().ok(), Some(c.clone()));
        assert!(is_trusted(&c));

        crate::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&s);
        let _ = std::fs::remove_dir_all(&c);
    }
}
