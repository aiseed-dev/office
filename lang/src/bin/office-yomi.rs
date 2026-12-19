//! `office-yomi` — the reading of Japanese text, one line in and one line out.
//!
//!   echo 日本語を読む | office-yomi          # にほんごをよむ
//!   office-yomi --parts < 文.txt             # 日本語/にほんご を/を 読む/よむ (a ? for an unknown kanji)
//!   office-yomi --pos < 文.txt               # each piece with its part of speech (for the proofreading rules)
//!
//! Needs the reading dictionary (`officework-yomi.bin`, see `OFFICEWORK_YOMI`).

use std::io::BufRead;

fn main() {
    let parts = std::env::args().any(|a| a == "--parts");
    let pos = std::env::args().any(|a| a == "--pos");
    let Some(y) = lang::ja::yomi::global() else {
        eprintln!("the reading dictionary is not installed (officework-yomi.bin; see OFFICEWORK_YOMI)");
        std::process::exit(1);
    };
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let ps = y.parts(&line);
        let out: Vec<String> = if pos {
            ps.iter().map(|p| format!("{}/{}/{}", &line[p.range.clone()], if p.known { p.reading.as_str() } else { "?" }, y.pos(p.left))).collect()
        } else if parts {
            ps.iter().map(|p| format!("{}/{}", &line[p.range.clone()], if p.known { p.reading.as_str() } else { "?" })).collect()
        } else {
            vec![ps.iter().map(|p| if p.known { p.reading.clone() } else { line[p.range.clone()].to_string() }).collect::<String>()]
        };
        println!("{}", out.join(" "));
    }
}
