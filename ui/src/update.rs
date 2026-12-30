//! "Check for updates" of the About page.
//!
//! The app connects only when the button is pressed: one GET to the list of releases on GitHub,
//! without anything about the user or the version in use. It shows whether there is a newer
//! version and opens the page of the release in the browser; it downloads and replaces nothing.
//! An app from apt or Homebrew is updated by them, so the command is shown instead of the page.

use std::cell::RefCell;

/// The newest release of the app. The releases of the other products are not marked as the
/// latest, and their tags do not begin with [`TAG`]
const NEWEST: &str = "https://api.github.com/repos/aiseed-dev/office/releases/latest";
const TAG: &str = "app-v";

/// What is shown under the button
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Check {
    /// Not pressed since the page was opened
    #[default]
    Idle,
    Busy,
    Latest,
    /// The number of the newer version
    New(String),
    Failed,
}

thread_local! {
    static STATE: RefCell<Check> = const { RefCell::new(Check::Idle) };
}

pub fn state() -> Check {
    STATE.with(|s| s.borrow().clone())
}

pub fn set(c: Check) {
    STATE.with(|s| *s.borrow_mut() = c);
}

/// Asks GitHub. It blocks: call it from a background thread
pub fn ask() -> Check {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    match webget::fetch(NEWEST, end) {
        Ok(answer) => read(&String::from_utf8_lossy(&answer), crate::about::APP_VERSION),
        Err(_) => Check::Failed,
    }
}

/// Reads the answer of GitHub for the version in use
fn read(answer: &str, now: &str) -> Check {
    let Some(newest) = tag_name(answer).and_then(|t| t.strip_prefix(TAG)) else { return Check::Failed };
    match (parts(newest), parts(now)) {
        (Some(a), Some(b)) if a > b => Check::New(newest.to_string()),
        (Some(_), Some(_)) => Check::Latest,
        _ => Check::Failed,
    }
}

/// The value of `tag_name`. Inside a text of the JSON the quotes have a backslash, so the notes of
/// a release cannot stand in for it
fn tag_name(json: &str) -> Option<&str> {
    let at = json.find("\"tag_name\"")? + "\"tag_name\"".len();
    let v = json[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    v.split('"').next()
}

/// A version as numbers that can be compared: `0.1.0-alpha.24` < `0.1.0-beta.1` < `0.1.0-rc.1` <
/// `0.1.0`. None for anything else, so nothing but such a number is shown or put in an address
fn parts(v: &str) -> Option<([u32; 3], u8, u32)> {
    let num = |s: &str| (s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let mut it = core.split('.').map(num);
    let three = [it.next()??, it.next()??, it.next()??];
    if it.next().is_some() {
        return None;
    }
    let Some(pre) = pre else { return Some((three, 3, 0)) };
    let (name, n) = pre.split_once('.')?;
    let rank = ["alpha", "beta", "rc"].iter().position(|k| *k == name)? as u8;
    Some((three, rank, num(n)?))
}

/// The page of a release, with what changed and the files
pub fn page_of(version: &str) -> String {
    format!("{}/releases/tag/{TAG}{version}", crate::about::SOURCE_URL)
}

/// The command that updates an app installed by apt or Homebrew, None for the others. The `.deb`
/// puts the program into `/opt/aiseed-office` (packaging/make-linux.sh); the link in `/usr/bin`
/// is followed by `current_exe`
pub fn command() -> Option<&'static str> {
    let exe = std::env::current_exe().ok()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    command_for(std::env::consts::OS, &exe.to_string_lossy(), |p| std::path::Path::new(p).exists())
}

fn command_for(os: &str, exe: &str, there: impl Fn(&str) -> bool) -> Option<&'static str> {
    match os {
        "linux" if exe.starts_with("/opt/aiseed-office/") && there("/etc/apt/sources.list.d/aiseed-office.sources") => {
            Some("sudo apt update && sudo apt install aiseed-office")
        }
        "macos" if exe.starts_with("/Applications/") && there("/opt/homebrew/Caskroom/aiseed-office") => {
            Some("brew update && brew upgrade --cask aiseed-office")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_release_is_told_and_an_older_one_is_not() {
        let a = |tag: &str| format!(r#"{{"html_url":"https://example.com/x","tag_name":"{tag}","body":"a \"tag_name\":\"app-v9.9.9\" b"}}"#);
        let now = "0.1.0-alpha.24";
        for v in ["0.1.0-alpha.25", "0.1.0-alpha.100", "0.1.0-beta.1", "0.1.0-rc.1", "0.1.0", "0.2.0-alpha.1", "1.0.0"] {
            assert_eq!(read(&a(&format!("app-v{v}")), now), Check::New(v.into()));
        }
        for v in ["0.1.0-alpha.24", "0.1.0-alpha.9", "0.0.9"] {
            assert_eq!(read(&a(&format!("app-v{v}")), now), Check::Latest, "{v}");
        }
        assert_eq!(read(&a("app-v0.1.0-alpha.24"), "0.1.0"), Check::Latest);
        // The notes of the release come first: the quotes in them are escaped
        let first = r#"{"body":"\"tag_name\":\"app-v9.9.9\"","tag_name": "app-v0.1.0-alpha.25"}"#;
        assert_eq!(read(first, now), Check::New("0.1.0-alpha.25".into()));
    }

    #[test]
    fn an_answer_that_is_not_a_version_of_the_app_is_a_failure() {
        for t in ["", "{}", "<html>", r#"{"message":"API rate limit exceeded"}"#, r#"{"tag_name":null}"#,
            r#"{"tag_name":"v0.23.0"}"#, r#"{"tag_name":"officepress-v0.1.0a2"}"#, r#"{"tag_name":"app-v1.0"}"#,
            r#"{"tag_name":"app-v1.0.0/../../x"}"#, r#"{"tag_name":"app-v+1.0.0"}"#, r#"{"tag_name":"app-v1.0.0-alpha.1&x"}"#,
            r#"{"tag_name":"app-v99999999999.0.0"}"#]
        {
            assert_eq!(read(t, "0.1.0-alpha.24"), Check::Failed, "{t}");
        }
    }

    /// The version of this build can be compared, or the button would always fail
    #[test]
    fn the_version_in_use_is_read() {
        assert!(parts(crate::about::APP_VERSION).is_some());
        assert_eq!(page_of("0.1.0-alpha.25"), "https://github.com/aiseed-dev/office/releases/tag/app-v0.1.0-alpha.25");
    }

    #[test]
    fn apt_and_homebrew_have_a_command_and_the_others_have_the_page() {
        let c = |os, exe, there| command_for(os, exe, |_| there);
        assert!(c("linux", "/opt/aiseed-office/aiseed-office", true).unwrap().contains("apt install aiseed-office"));
        assert_eq!(c("linux", "/opt/aiseed-office/aiseed-office", false), None);
        assert_eq!(c("linux", "/home/a/aiseed-office/aiseed-office", true), None);
        let mac = "/Applications/aiseed office.app/Contents/MacOS/aiseed-office";
        assert!(c("macos", mac, true).unwrap().contains("brew upgrade --cask aiseed-office"));
        assert_eq!(c("macos", mac, false), None);
        assert_eq!(c("windows", r"C:\Users\a\aiseed-office.exe", true), None);
    }
}
