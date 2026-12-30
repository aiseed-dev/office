//! What the file of a view held when it was last read or written here (Writer and Spreadsheet use
//! the same). Another program can change the file while it is open: a save compares the file with
//! this, and asks before it writes over something else.
//!
//! The content is compared, not the time: a file that was only touched, or written again with the
//! same content (a synchronised folder, a checkout by git), is not a changed file.
//!
//! The bytes of a package (docx, xlsx, and an encrypted one) are kept. A save carries over the
//! parts the model does not hold, and they have to come from the file that was read, not from
//! what another program put in its place since, nor from nothing when the file is gone.

use crate::damaged::same_file;
use std::hash::Hasher as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Seen {
    path: PathBuf,
    hash: u64,
    package: Option<Arc<Vec<u8>>>,
}

fn hash_of(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(bytes);
    h.finish()
}

impl Seen {
    /// The file at `path` holds `bytes`
    pub fn of(path: &Path, bytes: Vec<u8>) -> Seen {
        let hash = hash_of(&bytes);
        let package = bytes.starts_with(b"PK") || bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]);
        Seen { path: path.to_path_buf(), hash, package: package.then(|| Arc::new(bytes)) }
    }

    /// The file at `path` as it is now
    pub fn now(path: &Path) -> Option<Seen> {
        std::fs::read(path).ok().map(|b| Seen::of(path, b))
    }

    pub fn is_for(&self, path: &Path) -> bool {
        self.path == path || same_file(&self.path, path)
    }

    /// The file was renamed by this app
    pub fn moved(&mut self, from: &Path, to: &Path) {
        if self.path == from {
            self.path = to.to_path_buf();
        }
    }

    /// Whether the file holds something else now. False for a file that is gone (a save makes it
    /// again)
    pub fn changed(&self) -> bool {
        std::fs::read(&self.path).is_ok_and(|b| hash_of(&b) != self.hash)
    }

    /// Writing over what is in the file now is allowed. The package that was read stays
    pub fn allow(&mut self) {
        if let Ok(b) = std::fs::read(&self.path) {
            self.hash = hash_of(&b);
        }
    }

    /// The package as it was read or written here (None for a text file)
    pub fn package(&self) -> Option<Vec<u8>> {
        self.package.as_ref().map(|b| b.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_content_is_a_change_and_the_same_content_is_not() {
        let dir = std::env::temp_dir().join(format!("ops-seen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (p, q) = (dir.join("a.adoc"), dir.join("b.adoc"));
        std::fs::write(&p, "one").unwrap();
        let mut s = Seen::now(&p).unwrap();
        assert!(s.is_for(&p) && !s.is_for(&q) && s.package().is_none());
        std::fs::write(&p, "one").unwrap();
        assert!(!s.changed(), "written again with the same content");
        // The same length, and perhaps the same time
        std::fs::write(&p, "two").unwrap();
        assert!(s.changed());
        std::fs::remove_file(&p).unwrap();
        assert!(!s.changed(), "a file that is gone");
        std::fs::write(&q, "one").unwrap();
        s.moved(&p, &q);
        assert!(s.is_for(&q) && !s.changed());
        std::fs::write(&q, "three").unwrap();
        assert!(s.changed());
        s.allow();
        assert!(!s.changed());
        assert_eq!(Seen::of(&q, b"PK..".to_vec()).package().unwrap(), b"PK..");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
