// Embeds the version of the app (officework/Cargo.toml, package aiseed-office) and the version
// of the engine (pysheet/Cargo.toml, officework on PyPI) for the About page.  Reading the two
// files here keeps one place for each number and adds no dependency.
use std::path::Path;

fn package_version(manifest: &Path) -> String {
    let text = std::fs::read_to_string(manifest)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", manifest.display()));
    let mut in_package = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_package = l == "[package]";
            continue;
        }
        if in_package && l.starts_with("version") {
            if let Some(v) = l.split('"').nth(1) {
                return v.to_string();
            }
        }
    }
    panic!("no package version in {}", manifest.display());
}

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let root = Path::new(&dir).parent().unwrap();
    for (var, rel) in [
        ("AISEED_OFFICE_VERSION", "officework/Cargo.toml"),
        ("OFFICEWORK_ENGINE_VERSION", "pysheet/Cargo.toml"),
    ] {
        let p = root.join(rel);
        println!("cargo:rerun-if-changed={}", p.display());
        println!("cargo:rustc-env={var}={}", package_version(&p));
    }
    println!("cargo:rerun-if-changed=build.rs");
}
