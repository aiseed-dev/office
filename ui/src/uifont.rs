//! The family the window's text is drawn in.
//!
//! One function serves every app's root and the panels that need a bold face. The default
//! system family has no bold face for Chinese, Japanese and Korean letters here, so the
//! family is chosen from a per-language, per-OS list of candidates, and only a family that is
//! installed and has a bold face is taken.

/// The operating system the candidate lists are written for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Os {
    Linux,
    Mac,
    Windows,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(target_os = "windows") {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

/// Families to try, in order, for a UI language (`ja`, `ko`, `zh`, `zh-tw`, or any other tag).
pub fn candidates(lang: &str, os: Os) -> &'static [&'static str] {
    let l = lang.to_ascii_lowercase().replace('_', "-");
    let kind = match l.as_str() {
        "ja" => 1,
        "ko" => 2,
        "zh-tw" | "zh-hk" | "zh-hant" => 4,
        s if s == "zh" || s.starts_with("zh-") => 3,
        _ => 0,
    };
    match (os, kind) {
        (Os::Linux, 1) => &["Noto Sans CJK JP"],
        (Os::Linux, 2) => &["Noto Sans CJK KR", "Noto Sans CJK JP"],
        (Os::Linux, 3) => &["Noto Sans CJK SC", "Noto Sans CJK JP"],
        (Os::Linux, 4) => &["Noto Sans CJK TC", "Noto Sans CJK JP"],
        (Os::Linux, _) => &["Noto Sans", "Noto Sans CJK JP"],
        (Os::Mac, 1) => &["Hiragino Sans"],
        (Os::Mac, 2) => &["Apple SD Gothic Neo", "Hiragino Sans"],
        (Os::Mac, 3) => &["PingFang SC", "Hiragino Sans"],
        (Os::Mac, 4) => &["PingFang TC", "Hiragino Sans"],
        (Os::Mac, _) => &["Helvetica Neue", "Hiragino Sans"],
        (Os::Windows, 1) => &["Yu Gothic UI"],
        (Os::Windows, 2) => &["Malgun Gothic", "Yu Gothic UI"],
        (Os::Windows, 3) => &["Microsoft YaHei UI", "Yu Gothic UI"],
        (Os::Windows, 4) => &["Microsoft JhengHei UI", "Yu Gothic UI"],
        (Os::Windows, _) => &["Segoe UI", "Yu Gothic UI"],
    }
}

/// The first candidate that `has_bold` accepts (it answers for a family name that is
/// installed with a bold face).
pub fn choose(lang: &str, os: Os, has_bold: impl Fn(&str) -> bool) -> Option<&'static str> {
    candidates(lang, os).iter().copied().find(|n| has_bold(n))
}

/// The installed family name for this machine's screen text in the UI language, or `None`
/// when no candidate is installed with a bold face (the caller keeps what it used before).
pub fn screen_family(lang: &str) -> Option<String> {
    choose(lang, Os::current(), |n| match typeset::font::for_document(Some(n)) {
        Ok((f, true)) => typeset::font::faces(&f.name).iter().any(|x| x.bold),
        _ => false,
    })
    .and_then(|n| typeset::font::for_document(Some(n)).ok())
    .map(|(f, _)| f.name.clone())
}

/// The family for the current UI language.
pub fn ui_family() -> Option<String> {
    // The language changes only by restarting, so the answer is kept
    static CACHE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| screen_family(crate::settings::language())).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_installed_candidate_with_a_bold_face_wins() {
        let present = ["Noto Sans CJK JP", "Noto Sans CJK SC"];
        let has = |n: &str| present.contains(&n);
        assert_eq!(choose("ja", Os::Linux, has), Some("Noto Sans CJK JP"));
        assert_eq!(choose("zh", Os::Linux, has), Some("Noto Sans CJK SC"));
        // Traditional Chinese falls back to the Japanese family when TC is absent
        assert_eq!(choose("zh_tw", Os::Linux, has), Some("Noto Sans CJK JP"));
        assert_eq!(choose("ko", Os::Linux, has), Some("Noto Sans CJK JP"));
        assert_eq!(choose("de", Os::Linux, has), Some("Noto Sans CJK JP"));
    }

    #[test]
    fn nothing_is_chosen_when_no_candidate_is_present() {
        assert_eq!(choose("ja", Os::Mac, |_| false), None);
        assert_eq!(choose("ko", Os::Windows, |n| n == "Hiragino Sans"), None);
        assert_eq!(choose("ko", Os::Mac, |n| n == "Apple SD Gothic Neo"), Some("Apple SD Gothic Neo"));
    }
}
