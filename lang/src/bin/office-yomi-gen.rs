//! Makes the reading dictionary file from a Mozc `dictionary_oss` folder.
//!
//!     office-yomi-gen <dictionary_oss folder> <output folder> [mozc commit]
//!
//! Writes `officework-yomi.bin` and `LICENSE-mozc-dictionary.txt` (the licence
//! texts, which must be shipped with the file) into the output folder.
//! The folder must also hold the Mozc `LICENSE`, which sits at the top of the
//! Mozc repository and not in `dictionary_oss`: copy it in first (yomi.yml does).

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: office-yomi-gen <dictionary_oss folder> <output folder> [mozc commit]");
        std::process::exit(2);
    }
    let src = Path::new(&args[0]);
    let out = Path::new(&args[1]);
    let commit = args.get(2).cloned().unwrap_or_else(|| {
        // The folder of a download is named after the commit
        src.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    });
    let read = |n: &str| std::fs::read_to_string(src.join(n)).unwrap_or_else(|e| {
        eprintln!("{n}: {e}");
        std::process::exit(1);
    });
    let licence = format!(
        "Reading dictionary for officework, made from the Mozc open source dictionary\n\
         (google/mozc, src/data/dictionary_oss), commit {commit}.\n\n\
         ===== LICENSE (Mozc) =====\n{}\n\n===== README.txt (IPAdic and Okinawa dictionary licences) =====\n{}\n",
        read("LICENSE"),
        read("README.txt")
    );
    let bytes = lang::ja::yomi::build::from_mozc_dir(src, &licence).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    std::fs::create_dir_all(out).expect("cannot make the output folder");
    std::fs::write(out.join(lang::ja::yomi::FILE_NAME), &bytes).expect("cannot write the file");
    std::fs::write(out.join("LICENSE-mozc-dictionary.txt"), licence).expect("cannot write the licence");
    println!("{}: {} bytes", lang::ja::yomi::FILE_NAME, bytes.len());
}
