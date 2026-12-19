//! Tests of the one lookup of formats (`theme::resolve` and the functions beside it) and of
//! the name of the format in the head of a document (`:書式:`, and `書式:` in Markdown front matter)

use crate::theme::{self, Lookup};
use std::path::{Path, PathBuf};

/// A folder of the test with a settings folder beside it, removed when the test ends
struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let base = std::env::temp_dir().join(format!("jo-format-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("docs")).unwrap();
        std::fs::create_dir_all(base.join("config")).unwrap();
        Tmp(base)
    }
    fn docs(&self) -> PathBuf {
        self.0.join("docs")
    }
    fn config(&self) -> PathBuf {
        self.0.join("config")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn put(dir: &Path, rel: &str, text: &str) {
    let at = dir.join(rel);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

const BIG: &str = "[文書]\n大きさ = 20\n";
const SMALL: &str = "[文書]\n大きさ = 9\n";

fn size_of(t: &theme::Theme) -> Option<f32> {
    t.size_pt
}

#[test]
fn the_folder_comes_before_the_shared_format_and_a_missing_name_gives_the_default() {
    let t = Tmp::new("order");
    put(&t.docs(), "書式/通知文.toml", BIG);
    put(&t.config(), "書式/通知文.toml", SMALL);
    put(&t.config(), "書式/共通.toml", SMALL);
    let docs = t.docs();
    let (th, at) = theme::resolve_in(&[docs.as_path()], Some("通知文"), None, &t.config());
    assert_eq!(size_of(&th), Some(20.0));
    assert_eq!(at, Some(docs.join("書式/通知文.toml")));
    // A name the folder does not have is read from the shared folder
    let (th, at) = theme::resolve_in(&[docs.as_path()], Some("共通"), None, &t.config());
    assert_eq!(size_of(&th), Some(9.0));
    assert_eq!(at, Some(t.config().join("書式/共通.toml")));
    // A name nobody has: the built-in default, and no file
    let (_, at) = theme::resolve_in(&[docs.as_path()], Some("無い"), None, &t.config());
    assert_eq!(at, None);
}

#[test]
fn without_a_name_the_standard_of_the_folder_is_used_and_the_old_files_still_are() {
    let t = Tmp::new("std");
    let docs = t.docs();
    put(&docs, "テンプレート.toml", BIG);
    let (th, at) = theme::resolve_in(&[docs.as_path()], None, None, &t.config());
    assert_eq!(size_of(&th), Some(20.0));
    assert_eq!(at, Some(docs.join("テンプレート.toml")));
    put(&docs, "書式/標準.toml", SMALL);
    let (th, _) = theme::resolve_in(&[docs.as_path()], None, None, &t.config());
    assert_eq!(size_of(&th), Some(9.0), "書式/標準.toml comes before the old file");
    // The old file beside the document, by name
    put(&docs, "古い.toml", BIG);
    let (_, at) = theme::resolve_in(&[docs.as_path()], Some("古い"), None, &t.config());
    assert_eq!(at, Some(docs.join("古い.toml")));
}

#[test]
fn a_variant_lies_over_the_machine_standard_only_and_falls_back_to_the_format() {
    let t = Tmp::new("variant");
    let docs = t.docs();
    // The base says the size; the variant says nothing about it
    put(&docs, "書式/通知文.toml", BIG);
    put(&docs, "書式/通知文-web.toml", "[組み方]\n横幅 = \"可変\"\n");
    let (th, at) = theme::resolve_in(&[docs.as_path()], Some("通知文"), Some("web"), &t.config());
    assert_eq!(at, Some(docs.join("書式/通知文-web.toml")));
    assert!(th.setting.fluid);
    assert_ne!(size_of(&th), Some(20.0), "the variant does not lie over its base");
    // No print variant: what the format itself gives, and no file
    let (th, at) = theme::resolve_in(&[docs.as_path()], Some("通知文"), Some("印刷"), &t.config());
    assert_eq!(at, None);
    assert_eq!(size_of(&th), Some(20.0));
    // A broken variant is reported by `lookup` and falls back for `resolve_in`
    put(&docs, "書式/通知文-印刷.toml", "[組み方\n");
    assert!(matches!(
        theme::lookup(&[docs.as_path()], Some("通知文"), Some("印刷"), &t.config()),
        Lookup::Broken { .. }
    ));
    let (th, at) = theme::resolve_in(&[docs.as_path()], Some("通知文"), Some("印刷"), &t.config());
    assert_eq!((at, size_of(&th)), (None, Some(20.0)));
}

#[test]
fn the_names_leave_out_the_variants_and_the_standard_comes_first() {
    let t = Tmp::new("names");
    let docs = t.docs();
    put(&docs, "書式/報告書.toml", BIG);
    put(&docs, "書式/通知文.toml", BIG);
    put(&docs, "書式/通知文-web.toml", BIG);
    put(&docs, "書式/通知文-印刷.toml", BIG);
    put(&docs, "書式/通知文-docx.toml", BIG);
    put(&docs, "書式/メモ.txt", "x");
    assert_eq!(theme::folder_format_names(&docs), ["標準", "報告書", "通知文"]);
    assert_eq!(theme::format_variants(&docs, "通知文"), ["web", "印刷", "docx"]);
    assert!(theme::format_variants(&docs, "報告書").is_empty());
    put(&t.config(), "書式/標準.toml", BIG);
    put(&t.config(), "書式/あ.toml", BIG);
    put(&t.config(), "書式/あ-web.toml", BIG);
    put(&t.config(), "templates/い.toml", BIG);
    assert_eq!(theme::shared_format_names_in(&t.config()), ["標準", "あ", "い"]);
}

#[test]
fn a_variant_is_a_whole_copy_of_the_base_and_the_web_one_is_fluid() {
    let t = Tmp::new("make");
    let docs = t.docs();
    put(&docs, "書式/通知文.toml", BIG);
    let web = theme::make_variant_in(&docs, "通知文", "web", &t.config()).unwrap();
    assert_eq!(web, docs.join("書式/通知文-web.toml"));
    let (th, at) = theme::resolve_in(&[docs.as_path()], Some("通知文"), Some("web"), &t.config());
    assert_eq!(at, Some(web));
    assert!(th.setting.fluid);
    assert_eq!(size_of(&th), Some(20.0), "the copy says the size by itself");
    // `print` is the Japanese 印刷
    let pr = theme::make_variant_in(&docs, "通知文", "print", &t.config()).unwrap();
    assert_eq!(pr, docs.join("書式/通知文-印刷.toml"));
    assert!(!theme::resolve_in(&[docs.as_path()], Some("通知文"), Some("印刷"), &t.config()).0.setting.fluid);
    // Nothing is overwritten, and an unknown purpose or format is refused
    assert!(theme::make_variant_in(&docs, "通知文", "web", &t.config()).is_err());
    assert!(theme::make_variant_in(&docs, "通知文", "pdf", &t.config()).is_err());
    assert!(theme::make_variant_in(&docs, "無い", "web", &t.config()).is_err());
    // The standard without a file in the folder is made from the standard of the machine
    assert!(theme::make_variant_in(&docs, "標準", "印刷", &t.config()).is_ok());
}

#[test]
fn a_copy_of_a_format_takes_its_variants_and_refuses_an_existing_name() {
    let t = Tmp::new("copy");
    let docs = t.docs();
    put(&docs, "書式/通知文.toml", BIG);
    put(&docs, "書式/通知文-web.toml", SMALL);
    put(&t.config(), "書式/共通.toml", SMALL);
    let made = theme::copy_format_in(&docs, "通知文", "通知文2", &t.config()).unwrap();
    assert_eq!(made.len(), 2);
    assert!(docs.join("書式/通知文2-web.toml").is_file());
    // From a shared format
    theme::copy_format_in(&docs, "共通", "共通の写し", &t.config()).unwrap();
    assert!(docs.join("書式/共通の写し.toml").is_file());
    // The existing name is refused, nothing is overwritten
    assert!(theme::copy_format_in(&docs, "通知文", "通知文2", &t.config()).is_err());
    assert!(theme::copy_format_in(&docs, "通知文", "通知文", &t.config()).is_err());
    assert!(theme::copy_format_in(&docs, "無い", "x", &t.config()).is_err());
    assert!(theme::copy_format_in(&docs, "通知文", "../x", &t.config()).is_err());
    assert!(theme::copy_format_in(&docs, "標準", "新標準", &t.config()).is_ok());
}

// ---- The name in the head of a document ----

#[test]
fn adoc_sets_replaces_and_clears_the_name() {
    let mut d = crate::adoc::parse("= 通知\n:author: 山田\n\n本文です。\n").unwrap();
    d.set_format_name(Some("通知文"), false);
    let text = crate::adoc::write(&d);
    assert!(text.contains(":書式: 通知文\n") && text.contains(":author: 山田\n"), "{text}");
    assert_eq!(crate::adoc::parse(&text).unwrap().format_name(), Some("通知文"));
    // An old key is replaced by the new one
    let mut d = crate::adoc::parse("= 通知\n:template: 古い\n\n本文です。\n").unwrap();
    d.set_format_name(Some("新しい"), false);
    let text = crate::adoc::write(&d);
    assert!(text.contains(":書式: 新しい\n") && !text.contains(":template:"), "{text}");
    d.set_format_name(None, false);
    let text = crate::adoc::write(&d);
    assert!(!text.contains("書式") && !text.contains(":template"), "{text}");
    assert_eq!(crate::adoc::parse(&text).unwrap().format_name(), None);
}

#[test]
fn markdown_reads_the_name_from_front_matter() {
    for key in ["書式", "template", "テンプレート"] {
        let d = crate::md::read(&format!("---\n{key}: 通知文\ntitle: 通知\n---\n\n本文です。\n"));
        assert_eq!(d.format_name(), Some("通知文"), "{key}");
    }
    let d = crate::md::read("---\n書式: \"社内: 標準\"\n---\n\n本文\n");
    assert_eq!(d.format_name(), Some("社内: 標準"));
    assert_eq!(crate::md::read("本文です。\n").format_name(), None);
}

#[test]
fn markdown_sets_and_clears_the_name_and_keeps_the_other_keys() {
    // A file without front matter gets it
    let mut d = crate::md::read("# 見出し\n\n本文です。\n");
    d.set_format_name(Some("通知文"), true);
    let (text, _) = crate::md::write(&d);
    assert!(text.starts_with("---\n書式: 通知文\n---\n"), "{text}");
    assert_eq!(crate::md::read(&text).format_name(), Some("通知文"));
    // No name and no front matter: the file is not given any
    let mut d = crate::md::read("# 見出し\n\n本文です。\n");
    d.set_format_name(None, true);
    let (text, _) = crate::md::write(&d);
    assert!(!text.contains("---"), "{text}");
    // Other keys, a list and a comment stay; the line is replaced where it was
    let src = "---\ntitle: 通知\n# 注釈\n書式: 古い\ntags:\n  - a\n  - b\n---\n\n本文です。\n";
    let mut d = crate::md::read(src);
    d.set_format_name(Some("新しい"), true);
    let (text, _) = crate::md::write(&d);
    assert!(text.contains("書式: 新しい\n") && !text.contains("古い"), "{text}");
    for keep in ["title: 通知", "# 注釈", "tags:\n  - a\n  - b"] {
        assert!(text.contains(keep), "{keep} lost: {text}");
    }
    d.set_format_name(None, true);
    let (text, _) = crate::md::write(&d);
    assert!(!text.contains("書式") && text.contains("tags:\n  - a") && text.contains("title: 通知"), "{text}");
    // When the line is the only entry, the whole front matter goes
    let mut d = crate::md::read("---\n書式: 通知文\n---\n\n本文です。\n");
    d.set_format_name(None, true);
    let (text, _) = crate::md::write(&d);
    assert_eq!(text, "本文です。\n", "{text:?}");
}

#[test]
fn html_says_the_language_of_the_document() {
    let th = theme::default_theme();
    let ja = crate::html_write::page(&crate::adoc::parse("= 題\n\n本文です。\n").unwrap(), &th).html;
    assert!(ja.contains("<html lang=\"ja\">"), "unknown language falls back to ja");
    let en = crate::html_write::page(&crate::adoc::parse("= Title\n:lang: en\n\nBody.\n").unwrap(), &th).html;
    assert!(en.contains("<html lang=\"en\">"), "{}", &en[..80]);
    let md = crate::html_write::page(&crate::md::read("---\nlang: fr\n---\n\nCorps\n"), &th).html;
    assert!(md.contains("<html lang=\"fr\">"));
    let mut d = crate::adoc::parse("Body.\n").unwrap();
    d.lang_default.val = Some("de-DE".into());
    assert!(crate::html_write::page(&d, &th).html.contains("<html lang=\"de-DE\">"));
}

#[test]
fn the_name_is_set_in_the_text_of_an_adoc_without_touching_the_rest() {
    use crate::adoc::set_format_in_text as set;
    // After the title, before the other attributes
    let t = "= 通知\n:author: 山田\n\n本文です。\n";
    let a = set(t, Some("通知文"));
    assert_eq!(a, "= 通知\n:書式: 通知文\n:author: 山田\n\n本文です。\n");
    assert_eq!(crate::adoc::parse(&a).unwrap().format_name(), Some("通知文"));
    // Replaced where it is, under an old key too
    assert_eq!(set(&a, Some("別")), "= 通知\n:書式: 別\n:author: 山田\n\n本文です。\n");
    assert_eq!(set("= 通知\n:template: 古い\n\n本文\n", Some("新")), "= 通知\n:書式: 新\n\n本文\n");
    // Removed: back to the text as it was
    assert_eq!(set(&a, None), t);
    // After the author and revision lines
    assert_eq!(set("= 通知\n山田 太郎\nv1.0, 2026-12-18\n:toc:\n\n本文\n", Some("甲")), "= 通知\n山田 太郎\nv1.0, 2026-12-18\n:書式: 甲\n:toc:\n\n本文\n");
    // A title and nothing else
    assert_eq!(set("= 通知\n", Some("甲")), "= 通知\n:書式: 甲\n");
    // No title: the line is on top, with a blank line before the text
    let b = set("本文です。\n", Some("甲"));
    assert_eq!(b, ":書式: 甲\n\n本文です。\n");
    assert_eq!(crate::adoc::parse(&b).unwrap().format_name(), Some("甲"));
    assert_eq!(set(&b, None), "本文です。\n");
    // No name and no line: nothing changes
    assert_eq!(set("本文です。\n", None), "本文です。\n");
    assert_eq!(set("", Some("甲")), ":書式: 甲\n");
    // Not in the body
    assert_eq!(set("= 題\n\n:書式: 本文の中\n", None), "= 題\n\n:書式: 本文の中\n");
}

#[test]
fn what_an_upper_level_says_for_every_language_beats_a_lower_level_for_one() {
    let top = theme::parse("[文書]\n大きさ = 20\n").unwrap();
    let below = theme::parse("[文書]\n大きさ = 10.5\n[文書.en-us]\n大きさ = 11\n[文書.ko]\n書体 = \"X\"\n").unwrap();
    let th = theme::merge(top, below);
    for lang in ["en-us", "ja", "ko"] {
        assert_eq!(th.for_language(lang).size_pt, Some(20.0), "{lang}");
    }
    // A part of one language that says something the upper level does not say is kept
    assert_eq!(th.for_language("ko").font.as_deref(), Some("X"));
}
