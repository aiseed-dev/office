//! Phase timing for the layout, printed to stderr when `OFFICEWORK_TIMING` is set.

use std::sync::OnceLock;
use std::time::Instant;

/// Whether `OFFICEWORK_TIMING` is set
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OFFICEWORK_TIMING").is_some())
}

/// Prints the time between two marks: `Lap::new("lay")`, then `mark("compose")`, ...
pub struct Lap {
    name: &'static str,
    at: Option<Instant>,
    parts: Vec<(&'static str, f64)>,
}

impl Lap {
    pub fn new(name: &'static str) -> Lap {
        Lap { name, at: on().then(Instant::now), parts: Vec::new() }
    }

    pub fn mark(&mut self, what: &'static str) {
        if let Some(t) = self.at.as_mut() {
            let now = Instant::now();
            self.parts.push((what, now.duration_since(*t).as_secs_f64() * 1000.0));
            *t = now;
        }
    }
}

impl Drop for Lap {
    fn drop(&mut self) {
        if self.at.is_some() {
            let total: f64 = self.parts.iter().map(|p| p.1).sum();
            let list: Vec<String> = self.parts.iter().map(|(n, ms)| format!("{n} {ms:.1}")).collect();
            // The wall clock at the end (ms since the epoch), to set the phases against the
            // moment a key was sent
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0);
            eprintln!("[timing] {} {:.1} ms: {} @{:.2}", self.name, total, list.join(", "), at);
        }
    }
}
