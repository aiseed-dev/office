//! `office-spell` — spelling and notation check as a stand-alone tool.
//!
//! It can be put in a pipe by anybody:
//!
//!   office-spell 文書.txt
//!   cat 文書.txt | office-spell
//!   office-spell -l 文書.txt          # words only (the same form as hunspell -l)
//!
//! English is checked by the dictionary (`OFFICE_DICT`). Japanese is checked by the
//! notation, wording and okurigana rules.

use std::io::Read;

use lang::check::{Checker, Source};

fn main() {
    let mut list_only = false;
    let mut files: Vec<String> = Vec::new();
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "-l" | "--list" => list_only = true,
            "-h" | "--help" => {
                eprintln!("{}", HELP);
                return;
            }
            f => files.push(f.to_string()),
        }
    }

    let text = match read_input(&files) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("読めません: {e}");
            std::process::exit(2);
        }
    };

    let c = Checker::default();
    let r = c.check(&text);

    if list_only {
        for f in &r.findings {
            println!("{}", f.found);
        }
    } else {
        for f in &r.findings {
            let tool = match f.source {
                Source::Dictionary => "辞書",
            };
            let where_ = f.at.map(|a| format!("{a}")).unwrap_or_else(|| "?".into());
            let cand = if f.candidates.is_empty() {
                "(候補なし)".to_string()
            } else {
                f.candidates.join(" / ")
            };
            println!("{where_}\t{}\t{}\t→ {cand}\t[{tool}]", f.kind.label(), f.found);
        }
        eprintln!("{}", r.summary());
    }

    // If a part could not be checked, do not end with success:
    // exit code 0 is taken to mean "no problem"
    if !r.skipped.is_empty() {
        std::process::exit(3);
    }
    if !r.findings.is_empty() {
        std::process::exit(1);
    }
}

fn read_input(files: &[String]) -> Result<String, String> {
    if files.is_empty() {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).map_err(|e| e.to_string())?;
        return Ok(s);
    }
    let mut s = String::new();
    for f in files {
        s.push_str(&std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?);
        s.push('\n');
    }
    Ok(s)
}

const HELP: &str = "office-spell — 綴りと表記の検査

  office-spell [ファイル…]        指摘を出す(標準入力も可)
  office-spell -l                語だけ出す(hunspell -l と同じ形)

英語は辞書で、日本語は表記ゆれ・言い回し・送り仮名の規則で検査します。
日本語の誤変換(以外/意外など)は見つけません。

終了コード: 0=指摘なし 1=指摘あり 2=入力が読めない 3=検査できなかった部分がある

環境変数: OFFICE_DICT(辞書) OFFICE_DICT_USER(利用者の語)";
