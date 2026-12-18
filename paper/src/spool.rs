//! Sending a PDF to a printer the operating system knows.
//!
//! Linux and macOS go through CUPS: the printers come from `lpstat -e`, the default printer from
//! `lpstat -d`, and a PDF is sent with `lp`. Windows has no such command: there the printers come
//! from the Win32 print spooler and the pages are drawn on the printer as bitmaps (`winprint`),
//! without another program. Nothing here talks to the network by itself; a printer that the OS
//! lists is the OS's own business.

use std::ffi::OsString;
use std::path::Path;

/// Printing on Windows (and the sizes it works out, which are tested everywhere). It sits in this
/// folder's `winprint.rs`, next to this file.
#[path = "winprint.rs"]
pub mod winprint;

/// The printers of the machine and its default one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Printers {
    pub list: Vec<String>,
    pub default: Option<String>,
}

/// The names in the output of `lpstat -e`: one per line, blank lines and repeats dropped.
pub fn parse_destinations(out: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for line in out.lines() {
        let name = line.trim();
        if !name.is_empty() && !v.iter().any(|n| n == name) {
            v.push(name.to_string());
        }
    }
    v
}

/// The default printer in the output of `lpstat -d` (run with `LC_ALL=C`):
/// `system default destination: NAME`, or `no system default destination`.
/// A name of the form `printer/instance` is kept as it is.
pub fn parse_default(out: &str) -> Option<String> {
    out.lines().find_map(|l| {
        let name = l.trim().strip_prefix("system default destination:")?.trim();
        (!name.is_empty()).then(|| name.to_string())
    })
}

/// Whether this build can send a PDF to a printer at all.
pub fn available() -> bool {
    cfg!(unix) || cfg!(all(windows, feature = "raster"))
}

/// The arguments of `lp` for one PDF. `printer` is `None` for the system default.
/// A name that starts with `-` is refused, because `lp` would read it as an option.
pub fn lp_args(printer: Option<&str>, copies: u32, title: Option<&str>, file: &Path) -> Result<Vec<OsString>, String> {
    let mut a: Vec<OsString> = Vec::new();
    if let Some(p) = printer {
        if p.is_empty() || p.starts_with('-') {
            return Err(format!("invalid printer name: {p}"));
        }
        a.push("-d".into());
        a.push(p.into());
    }
    a.push("-n".into());
    a.push(copies.clamp(1, 32767).to_string().into());
    if let Some(t) = title {
        a.push("-t".into());
        a.push(t.into());
    }
    a.push(file.as_os_str().to_owned());
    Ok(a)
}

/// The printers, from the OS. Empty when there is no CUPS (or no `lpstat`); on Windows the
/// printers of the print spooler.
#[cfg(unix)]
pub fn printers() -> Printers {
    let run = |arg: &str| {
        std::process::Command::new("lpstat")
            .arg(arg)
            .env("LC_ALL", "C")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let list = run("-e").map(|s| parse_destinations(&s)).unwrap_or_default();
    let default = run("-d").and_then(|s| parse_default(&s)).filter(|d| list.contains(d));
    Printers { list, default }
}

#[cfg(windows)]
pub fn printers() -> Printers {
    winprint::printers()
}

#[cfg(not(any(unix, windows)))]
pub fn printers() -> Printers {
    Printers::default()
}

/// Sends the PDF `file` to `printer` (`None` is the default one) with `lp`. It returns what
/// `lp` answers (for example `request id is HL-1 (1 file(s))`), or its message when it fails.
#[cfg(unix)]
pub fn print_pdf(file: &Path, printer: Option<&str>, copies: u32, title: Option<&str>) -> Result<String, String> {
    let args = lp_args(printer, copies, title, file)?;
    let out = std::process::Command::new("lp")
        .args(&args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("lp: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let e = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if e.is_empty() { format!("lp failed ({})", out.status) } else { e })
    }
}

#[cfg(not(unix))]
pub fn print_pdf(_file: &Path, _printer: Option<&str>, _copies: u32, _title: Option<&str>) -> Result<String, String> {
    Err("printing to a printer is not available on this system; save the PDF instead".into())
}

/// Makes a PDF in `dir` with `make`, sends it to `printer` with `lp`, and removes the file
/// again (CUPS keeps its own copy). `make` gets the path to write; when it fails or writes
/// nothing, its message is the error and nothing is sent.
///
/// On Windows the PDF is not what is sent: `make` writes it the same way, and the pages it
/// writes are drawn on the printer (`winprint`), `copies` times.
pub fn print_with(
    dir: &Path,
    make: impl FnOnce(&Path) -> Result<(), String>,
    printer: Option<&str>,
    copies: u32,
    title: Option<&str>,
) -> Result<String, String> {
    #[cfg(windows)]
    return winprint::print_with(dir, make, printer, copies, title);
    #[cfg(not(windows))]
    print_with_lp(dir, make, printer, copies, title)
}

#[cfg(not(windows))]
fn print_with_lp(
    dir: &Path,
    make: impl FnOnce(&Path) -> Result<(), String>,
    printer: Option<&str>,
    copies: u32,
    title: Option<&str>,
) -> Result<String, String> {
    // Refuse a printer name that `lp` would read as an option before any PDF is made
    lp_args(printer, copies, title, Path::new("x.pdf"))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("aiseed-office-print-{}.pdf", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let made = make(&file);
    let sent = match made {
        Ok(()) if file.exists() => print_pdf(&file, printer, copies, title),
        Ok(()) => Err("the PDF was not written".to_string()),
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&file);
    sent
}

/// The printer the Print page starts with: the one saved in settings.toml when the machine
/// still has it, otherwise the machine's default, and `None` ("Save as PDF") when there is
/// neither. `saved` is the value of the `printer` key: absent for no choice
/// yet, empty for "Save as PDF".
pub fn initial_choice(p: &Printers, saved: Option<&str>) -> Option<String> {
    match saved {
        Some("") => None,
        Some(s) if p.list.iter().any(|n| n == s) => Some(s.to_string()),
        _ => p.default.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destinations_are_one_per_line() {
        let out = "Brother_HL_L3240CDW_series\nHL-L3240CDW\n\n  HL-L3240CDW  \n";
        assert_eq!(parse_destinations(out), ["Brother_HL_L3240CDW_series", "HL-L3240CDW"]);
        assert!(parse_destinations("").is_empty());
    }

    #[test]
    fn the_default_is_read_from_the_english_line() {
        assert_eq!(parse_default("system default destination: HL-L3240CDW\n").as_deref(), Some("HL-L3240CDW"));
        assert_eq!(parse_default("system default destination: office/duplex\n").as_deref(), Some("office/duplex"));
        assert_eq!(parse_default("no system default destination\n"), None);
        assert_eq!(parse_default(""), None);
    }

    #[test]
    fn lp_gets_the_printer_the_copies_and_the_file() {
        let f = Path::new("/tmp/a b.pdf");
        let a = lp_args(Some("HL-1"), 3, Some("Book1"), f).unwrap();
        let a: Vec<String> = a.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(a, ["-d", "HL-1", "-n", "3", "-t", "Book1", "/tmp/a b.pdf"]);
        let a = lp_args(None, 0, None, f).unwrap();
        let a: Vec<String> = a.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(a, ["-n", "1", "/tmp/a b.pdf"]);
    }

    #[test]
    fn a_printer_name_that_looks_like_an_option_is_refused() {
        assert!(lp_args(Some("-o"), 1, None, Path::new("x.pdf")).is_err());
        assert!(lp_args(Some(""), 1, None, Path::new("x.pdf")).is_err());
    }

    #[test]
    fn a_failed_pdf_sends_nothing_and_leaves_no_file() {
        let d = std::env::temp_dir().join(format!("spool-test-{}", std::process::id()));
        let r = print_with(&d, |_| Err("no font".into()), Some("X"), 1, None);
        assert_eq!(r, Err("no font".to_string()));
        assert!(!d.join(format!("aiseed-office-print-{}.pdf", std::process::id())).exists());
        let r = print_with(&d, |_| Ok(()), Some("-bad"), 1, None);
        assert!(r.is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_start_choice_follows_the_saved_one_then_the_default() {
        let p = Printers { list: vec!["A".into(), "B".into()], default: Some("B".into()) };
        assert_eq!(initial_choice(&p, Some("A")).as_deref(), Some("A"));
        assert_eq!(initial_choice(&p, Some("")), None);
        assert_eq!(initial_choice(&p, Some("gone")).as_deref(), Some("B"));
        assert_eq!(initial_choice(&p, None).as_deref(), Some("B"));
        let none = Printers::default();
        assert_eq!(initial_choice(&none, None), None);
    }
}
