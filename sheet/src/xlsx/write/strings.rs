//! The shared strings of the workbook that is written

use super::*;

/// The text, the reading, its parts, the phonetic settings and the rich text of a string
type Key = (String, Option<String>, Option<String>, Option<String>, Option<String>);

pub(super) struct Strings {
    shared: Vec<String>,
    shared_ruby: Vec<Option<String>>,
    shared_seg: Vec<Option<String>>,
    shared_look: Vec<Option<book::PhoneticLook>>,
    shared_rich: Vec<Option<RichOut>>,
    pub idx: std::collections::HashMap<Key, usize>,
    pub idx_plain: std::collections::HashMap<String, usize>,
}

impl Strings {
    pub fn collect(book: &Book) -> Strings {
        // 共有文字列を集める(ふりがなも添える — 落とすと日本語の宝が消える)。
        // 同じ字で違う読みの2セルは、別の文字列にする(PHONETIC とふりがな表示がセルごとに合う)
        let mut shared: Vec<String> = Vec::new();
        let mut shared_ruby: Vec<Option<String>> = Vec::new();
        // The parts the reading is written in, for the strings that have a reading
        let mut shared_seg: Vec<Option<String>> = Vec::new();
        // The phonetic settings (`phoneticPr`) of the strings that have their own
        let mut shared_look: Vec<Option<book::PhoneticLook>> = Vec::new();
        // The runs of the strings that have rich text: the runs as the model holds them (to find the
        // original `<si>` again) and the same with every property filled in from the cell's format
        // (what is written)
        let mut shared_rich: Vec<Option<RichOut>> = Vec::new();
        let mut idx = std::collections::HashMap::new();
        // The strings that have no reading (nearly all of them) are looked up by their text alone,
        // so that no copy of the text is made for the lookup
        let mut idx_plain: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for sh in &book.sheets {
            for (p, c) in &sh.cells {
                if let Value::Text(t) = &c.value {
                    let ruby = sh.phonetics.get(p).filter(|r| !r.is_empty());
                    let look = sh.phonetic_look.get(p);
                    let rich = rich_out(book, sh, p, c, t);
                    if ruby.is_none() && look.is_none() && rich.is_none() {
                        if c.formula.is_some() {
                            continue; // written in the cell itself (`t="str"`)
                        }
                        if !idx_plain.contains_key(t.as_str()) {
                            idx_plain.insert(t.clone(), shared.len());
                            shared.push(t.clone());
                            shared_ruby.push(None);
                            shared_seg.push(None);
                            shared_look.push(None);
                            shared_rich.push(None);
                        }
                        continue;
                    }
                    let seg = ruby.and_then(|_| sh.phonetic_seg.get(p)).cloned();
                    let key = (t.clone(), ruby.cloned(), seg.clone(), look_key(look), rich.as_ref().map(|r| format!("{r:?}")));
                    if let std::collections::hash_map::Entry::Vacant(slot) = idx.entry(key) {
                        slot.insert(shared.len());
                        shared.push(t.clone());
                        shared_ruby.push(ruby.cloned());
                        shared_seg.push(seg);
                        shared_look.push(look.cloned());
                        shared_rich.push(rich);
                    }
                }
            }
        }
        Strings { shared, shared_ruby, shared_seg, shared_look, shared_rich, idx, idx_plain }
    }

    /// Writes `xl/sharedStrings.xml`
    pub fn write(
        &self,
        put: &mut Put<'_>,
        orig_shared: Option<&str>,
        orig_inline: std::collections::HashMap<String, String>,
        looks: &StylesOut,
    ) -> Result<(), String> {
        // **飾りの付いた字は原本のまま返します。** 字が変わっていないセルは
        // 色も太さも元どおりになります(2026-08-28、台帳の第4便)
        let mut decoration = orig_shared
            .map(crate::xlsx::read::rich_shared)
            .unwrap_or_default();
        // **共有文字列が先、シートの中が後。** 同じ字が両方にあるのは
        // 普通ではありませんが、あれば共有文字列の方が正です
        for (k, v) in orig_inline {
            decoration.entry(k).or_insert(v);
        }
        let Strings { shared, shared_ruby, shared_seg, shared_look, shared_rich, .. } = self;
        let si: String = shared
            .iter()
            .zip(shared_ruby)
            .zip(shared_seg)
            .zip(shared_look)
            .zip(shared_rich)
            .map(|((((s, ruby), seg), look), rich)| {
                let pr = look.as_ref().map(|l| phonetic_pr_xml(l, looks.styles_kept, &looks.guide_font_ids));
                // Rich text: the original `<si>` when the runs are the ones it holds (the file comes
                // back as it was), otherwise the runs as they are now
                if let Some(r) = rich {
                    let orig = ruby
                        .as_ref()
                        .and_then(|ru| seg.as_ref().and_then(|g| decoration.get(&format!("{s}\u{0}{ru}\u{0}{g}"))))
                        .or_else(|| decoration.get(&match ruby {
                            Some(ru) => format!("{s}\u{0}{ru}"),
                            None => s.clone(),
                        }));
                    return match orig {
                        Some(inner_xml) if crate::xlsx::read::runs_of_si(inner_xml) == r.model && ruby_unchanged(inner_xml, ruby.as_deref()) => match &pr {
                            Some(pr) => format!("<si>{}</si>", with_phonetic_pr(inner_xml, pr)),
                            None => format!("<si>{inner_xml}</si>"),
                        },
                        _ => rich_si(r, ruby.as_deref(), pr.as_deref()),
                    };
                }
                match ruby
                .as_ref()
                .and_then(|r| seg.as_ref().and_then(|g| decoration.get(&format!("{s}\u{0}{r}\u{0}{g}"))))
                .or_else(|| decoration.get(&match ruby {
                    Some(r) => format!("{s}\u{0}{r}"),
                    None => s.clone(),
                })) {
                // 飾りのある字。**ふりがなも原文に入っている**ので、そのまま。
                // ただし読みを書き替えてあるときは、原文の区切りが合わない
                Some(inner_xml) if ruby_unchanged(inner_xml, ruby.as_deref()) => match &pr {
                    Some(pr) => format!("<si>{}</si>", with_phonetic_pr(inner_xml, pr)),
                    None => format!("<si>{inner_xml}</si>"),
                },
                _ => plain_si(s, ruby.as_deref(), pr.as_deref()),
                }
            })
            .collect();
        put("xl/sharedStrings.xml", &format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sst xmlns="{NS}" count="{}" uniqueCount="{}">{si}</sst>"#, shared.len(), shared.len()))?;
        Ok(())
    }
}
