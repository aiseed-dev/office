//! **どの言語で組むかを決める、1本の規則。**
//!
//! 2026-08-30 発注者「どれも無ければ en です」。
//!
//! 決め方は上から順です。
//!
//! . 呼ぶ側が明に渡した言語(`Doc(lang=)` など)
//! . 環境変数 `OFFICE_LANG`
//! . 設定ファイル `~/.config/aiseed-office/settings.toml` の `language`
//! . OS の言語設定(`LC_ALL` → `LC_MESSAGES` → `LANG`)
//! . どれも無ければ `en-us`
//!
//! **ここに置いたのは、決め方が2つに分かれていたからです。** 画面
//! (`lang::i18n`)は上の順で決めていましたが、エンジン
//! (`typeset::font`)は設定も OS も見ずに `ja` の決め打ちでした。
//! Python から使うと必ず日本語の既定になり、ドイツ語の設定にしてある
//! 機械でも日本語で組まれます。
//!
//! `book` は依存を1つも持たないので、画面もエンジンもここを呼べます。

/// 設定ファイルの置き場(`~/.config/aiseed-office/settings.toml`)。
///
/// **`XDG_CONFIG_HOME` は見ません。** マクロの置き場(`pyrun::config_dir`)が
/// `HOME` だけを見ているので、ここだけ XDG を見ると、設定と
/// マクロが別の場所に分かれます(2026-08-30)。
pub fn settings_path() -> std::path::PathBuf {
    home().join(".config/aiseed-office/settings.toml")
}

/// The home folder that every settings path hangs off.
///
/// A test binary (cargo puts those in a `deps` folder) must never see the
/// user's real settings: a test that changes the theme or notes a recent file
/// would change the real ones. Here is the one place that all settings paths
/// go through (`pyrun::config_dir` and everything under it), so the guard
/// sits here and a new test cannot forget it: in a test binary, a `HOME`
/// that is not inside the temp folder is replaced by a per-process temp
/// folder. Tests that set their own `HOME` in the temp folder keep working.
pub fn home() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    if is_test_binary() {
        let tmp = std::env::temp_dir();
        return match home {
            Some(h) if h.starts_with(&tmp) => h,
            _ => tmp.join(format!("ow-test-home-{}", std::process::id())),
        };
    }
    home.unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// Whether this process is a cargo test binary (`target/<profile>/deps/<name>`).
fn is_test_binary() -> bool {
    static YES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *YES.get_or_init(|| {
        std::env::current_exe().ok().is_some_and(|exe| {
            let dir = exe.parent();
            let name = |d: Option<&std::path::Path>| {
                d.and_then(|d| d.file_name()).map(|n| n.to_os_string())
            };
            // Classic layout: target/<profile>/deps/<name>
            if name(dir).is_some_and(|n| n == "deps") {
                return true;
            }
            // Newer cargo layout: <build-dir>/<profile>/build/<package>/<hash>/out/<name>
            name(dir).is_some_and(|n| n == "out")
                && name(dir.and_then(|d| d.parent()).and_then(|d| d.parent()).and_then(|d| d.parent()))
                    .is_some_and(|n| n == "build")
        })
    })
}

/// 設定ファイルから1つ読む。無ければ `None`
pub fn setting(key: &str) -> Option<String> {
    let s = std::fs::read_to_string(settings_path()).ok()?;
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

/// **どれも無かったときの言語。**
///
/// 2026-08-30 発注者。前は `ja` でした。英語を主にしたので、手がかりが
/// 1つも無いときは英語で出します。日本語の機械では OS の言語が先に
/// 当たるので、この行まで落ちません。
///
/// 手がかりが1つも無いのは素の `en` と同じことなので、[`to_tag`] が
/// `en` に返すのと同じ `en-us` にします。
pub const FALLBACK: &str = "en-us";

/// The language of the system as our tag, `None` when there is none that can be read.
///
/// The order is `LC_ALL`, `LC_MESSAGES`, `LANG` (POSIX). Without any of them the setting of the
/// Mac ([`mac_language`]) or the display language of Windows ([`windows_language`]) is taken.
pub fn os_language() -> Option<String> {
    let mut any_set = false;
    for k in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        let Ok(v) = std::env::var(k) else { continue };
        any_set = true;
        if v.is_empty() || v == "C" || v == "POSIX" {
            continue;
        }
        if let Some(t) = to_tag(&v) {
            return Some(t);
        }
    }
    // The setting of the system is consulted only when no locale variable is set at
    // all (an app opened from the Finder or the Start menu). `LANG=C` is a deliberate
    // choice and stays English; the tests rely on that
    if any_set { None } else { mac_language().or_else(windows_language) }
}

/// **Mac の「言語と地域」の設定を読みます**(2026-09-10)。
///
/// Finder や Dock からアプリを開くと、環境変数 `LANG` は付きません
/// (代わりに `__CFBundleIdentifier` が付くので、それで見分けます)。
/// 環境変数だけを見ていた頃は、日本語の Mac でも画面が英語で出ていました
/// (alpha.2 の .dmg を入れて分かりました)。ターミナルから開くと `LANG` が
/// あるので気づきませんでした。
///
/// `defaults read -g AppleLanguages` の答えは
/// `(\n    "ja-JP",\n    "en-JP"\n)` の形なので、最初の引用符の中を取ります。
#[cfg(target_os = "macos")]
fn mac_language() -> Option<String> {
    // Only for an app opened from the Finder or the Dock: Launch Services
    // sets `__CFBundleIdentifier` there and nowhere else. A binary run from a
    // terminal (and the tests) keeps the POSIX rules above
    std::env::var_os("__CFBundleIdentifier")?;
    let out = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.split('"').nth(1)?;
    to_tag(first)
}

#[cfg(not(target_os = "macos"))]
fn mac_language() -> Option<String> {
    None
}

/// The display language of Windows: the first of the languages the user has set, for example
/// `ja-JP`. Windows sets no `LANG`, so the screen was in English on a Japanese PC.
#[cfg(windows)]
fn windows_language() -> Option<String> {
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let (mut count, mut len) = (0u32, 0u32);
    // SAFETY: a null buffer of length 0 asks for the length; the second call gets a buffer of it
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, std::ptr::null_mut(), &mut len) == 0 {
            return None;
        }
        let mut names = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, names.as_mut_ptr(), &mut len) == 0 {
            return None;
        }
        // The names stand one behind the other, each closed by a 0
        let first = names.split(|c| *c == 0).next()?;
        to_tag(&String::from_utf16_lossy(first))
    }
}

#[cfg(not(windows))]
fn windows_language() -> Option<String> {
    None
}

/// POSIX のロケールの字を札に直す。`ja_JP.UTF-8` → `ja`、`zh_TW` → `zh-tw`。
///
/// **国まで見るのは、国で分けている札だけ**です(`pt`/`pt-br`、
/// `zh`/`zh-tw`、`en-us`/`en-gb`)。台湾の人に簡体字を出さないためです。
///
/// **英語は日付の並びが国で割れています。** `m/d/yyyy` と `dd/mm/yyyy` の
/// どちらで出すかを決めるため、`en-us` と `en-gb` に分けています
/// (2026-08-30 発注者)。
///
/// 素の `en` は `en-us` です。国を名乗っていて、それが米国でないときだけ
/// `en-gb` にします。`en_GB` も `en_AU` も `en_IE` も `en-gb` です。
/// 豪・NZ・愛・南ア・印が `dd/mm/yyyy` を使うからで、2026-08-11 の
/// 判じ方をそのまま使っています。
pub fn to_tag(locale: &str) -> Option<String> {
    let core = locale.split(['.', '@']).next().unwrap_or(locale).replace('_', "-");
    if core.is_empty() {
        return None;
    }
    let lower = core.to_lowercase();
    if lower == "en" || lower.starts_with("en-") {
        let us = lower == "en" || lower.starts_with("en-us");
        return Some(if us { "en-us" } else { "en-gb" }.into());
    }
    for region_tag in ["pt-br", "zh-tw", "zh-hk"] {
        if lower.starts_with(region_tag) {
            return Some(if region_tag == "zh-hk" { "zh-tw".into() } else { region_tag.into() });
        }
    }
    // The Mac and Windows name the script too: `zh-Hant-TW`, `zh-Hant`
    if lower.starts_with("zh-hant") || lower.starts_with("zh-mo") {
        return Some("zh-tw".into());
    }
    let go = lower.split('-').next().unwrap_or(&lower);
    (!go.is_empty()).then(|| go.to_string())
}

/// **明の指定が無いときの言語。** 上の順で決めます
pub fn decide(known: Option<&str>) -> String {
    known
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| std::env::var("OFFICE_LANG").ok().filter(|s| !s.is_empty()))
        .or_else(|| setting("language"))
        .and_then(|raw| to_tag(&raw))
        .or_else(os_language)
        .unwrap_or_else(|| FALLBACK.to_string())
}

#[cfg(test)]
mod tests {
    /// No test may resolve the settings folder under the user's real home.
    /// Every crate's tests reach the folder through `settings_path`, so this
    /// one check covers them all.
    #[test]
    fn the_settings_folder_is_in_the_temp_folder_during_tests() {
        let tmp = std::env::temp_dir();
        assert!(super::settings_path().starts_with(&tmp), "{:?}", super::settings_path());
        assert!(super::home().starts_with(&tmp));
    }

    /// **札に直す。** 国で分けている物だけ国まで見ます
    #[test]
    fn a_posix_locale_becomes_our_tag() {
        for (from, want) in [
            ("ja_JP.UTF-8", "ja"),
            // 英語は国まで名乗ります(下の試験で細かく見ます)
            ("en_US.UTF-8", "en-us"),
            ("en", "en-us"),
            ("en_GB.UTF-8", "en-gb"),
            ("pt_BR.UTF-8", "pt-br"),
            ("pt_PT.UTF-8", "pt"),
            ("zh_TW", "zh-tw"),
            ("zh_HK.UTF-8", "zh-tw"),
            ("zh_CN.UTF-8", "zh"),
            ("de", "de"),
            // The names of Windows and of the Mac
            ("ja-JP", "ja"),
            ("zh-Hant-TW", "zh-tw"),
            ("zh-Hans-CN", "zh"),
        ] {
            assert_eq!(super::to_tag(from).as_deref(), Some(want), "{from}");
        }
        assert_eq!(super::to_tag(""), None);
    }

    /// **明の指定がいちばん強い。**
    #[test]
    fn an_explicit_language_wins() {
        assert_eq!(super::decide(Some("de")), "de");
        assert_eq!(super::decide(Some("pt_BR.UTF-8")), "pt-br");
    }

    /// **どれも無ければ英語。**(2026-08-30 発注者。前は ja でした)
    #[test]
    fn nothing_set_means_english() {
        // 環境変数を空にして呼びます。設定ファイルは機械のものを見るので、
        // ここでは「空の指定が明の指定として通らない」ことだけ見ます
        assert_eq!(super::decide(Some("")), super::decide(None));
        assert_eq!(super::FALLBACK, "en-us");
    }

}
