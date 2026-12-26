//! What a save takes from the original package: what has to be known of it before the text is
//! written, and the parts that are carried over

use super::*;

/// What the text and the headers are written with
pub(super) struct Before {
    /// The document as the original holds it
    pub doc: Option<Document>,
    /// The next free `w:numId` and `w:abstractNumId`
    pub next_ids: (u32, u32),
    /// Whether the original package keeps its numbering: only then do the paragraphs name the
    /// lists they read
    pub orig_num: bool,
    /// The names of the parts, and the ids of the relationships of the document
    pub used_names: std::collections::HashSet<String>,
    pub used_ids: std::collections::HashSet<String>,
    /// The relationships of the headers, footers and notes, by the name of their part
    pub part_rels: std::collections::BTreeMap<String, String>,
    /// The parts of the footnotes and the endnotes, by their usual names
    pub note_parts: std::collections::BTreeMap<&'static str, String>,
    /// `word/document.xml`
    pub document: Option<String>,
    /// Whether the indent of a table is that of Word before 2013
    /// (a new file says that it is of Word 2013 or later, `NEW_SETTINGS`)
    pub old_indent: bool,
}

impl Before {
    pub fn look<R: Read + Seek>(original: &mut Option<R>) -> Self {
        let doc: Option<Document> = original.as_mut().and_then(|r| {
            r.seek(std::io::SeekFrom::Start(0)).ok()?;
            let d = crate::read(&mut *r).ok().map(|(d, _)| d);
            r.seek(std::io::SeekFrom::Start(0)).ok()?;
            d
        });
        let mut next_ids = (1, 1);
        let orig_num = original.as_mut().is_some_and(|r| {
            let has = r.seek(std::io::SeekFrom::Start(0)).is_ok()
                && zip::ZipArchive::new(&mut *r).is_ok_and(|mut z| {
                    let name = z.file_names().find(|n| n.starts_with("word/numbering") && n.ends_with(".xml")).map(str::to_string);
                    if let Some(mut f) = name.and_then(|n| z.by_name(&n).ok()) {
                        let mut xml = String::new();
                        let _ = f.read_to_string(&mut xml);
                        next_ids = numbering_next_ids(&xml);
                        true
                    } else {
                        false
                    }
                });
            let _ = r.seek(std::io::SeekFrom::Start(0));
            has
        });
        let mut part_rels: std::collections::BTreeMap<String, String> = Default::default();
        let mut note_parts: std::collections::BTreeMap<&str, String> = Default::default();
        let (used_names, used_ids) = original.as_mut().map_or_else(Default::default, |r| {
            let mut names = std::collections::HashSet::new();
            let mut ids = std::collections::HashSet::new();
            if r.seek(std::io::SeekFrom::Start(0)).is_ok() {
                if let Ok(mut z) = zip::ZipArchive::new(&mut *r) {
                    names = z.file_names().map(str::to_string).collect();
                    // The notes. A part named `footnotes2.xml` is written with the usual name (below)
                    for (usual, stem) in [("word/footnotes.xml", "word/footnotes"), ("word/endnotes.xml", "word/endnotes")] {
                        let numbered = || names.iter().find(|n| n.strip_prefix(stem).and_then(|n| n.strip_suffix(".xml")).is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())));
                        let Some(name) = names.get(usual).or_else(numbered) else { continue };
                        let mut t = Vec::new();
                        if z.by_name(name).is_ok_and(|mut f| f.read_to_end(&mut t).is_ok()) {
                            note_parts.insert(usual, String::from_utf8_lossy(&t).into_owned());
                        }
                        let mut t = String::new();
                        if name != usual && z.by_name(&rels_path(name)).is_ok_and(|mut f| f.read_to_string(&mut t).is_ok()) {
                            part_rels.insert(rels_path(usual), t);
                        }
                    }
                    // The relationships of the headers, footers and notes
                    for n in names.iter().filter(|n| n.starts_with("word/_rels/") && !n.ends_with("/document.xml.rels")) {
                        let mut t = String::new();
                        if z.by_name(n).is_ok_and(|mut f| f.read_to_string(&mut t).is_ok()) {
                            part_rels.insert(n.clone(), t);
                        }
                    }
                    if let Ok(mut f) = z.by_name("word/_rels/document.xml.rels") {
                        let mut t = String::new();
                        let _ = f.read_to_string(&mut t);
                        for part in t.split("Id=\"").skip(1) {
                            if let Some(e) = part.find('"') {
                                ids.insert(part[..e].to_string());
                            }
                        }
                    }
                }
            }
            let _ = r.seek(std::io::SeekFrom::Start(0));
            (names, ids)
        });
        let document: Option<String> = original.as_mut().and_then(|r| {
            r.seek(std::io::SeekFrom::Start(0)).ok()?;
            let text = zip::ZipArchive::new(&mut *r).ok().and_then(|mut z| {
                let mut f = z.by_name("word/document.xml").ok()?;
                let mut t = String::new();
                f.read_to_string(&mut t).ok()?;
                Some(t)
            });
            let _ = r.seek(std::io::SeekFrom::Start(0));
            text
        });
        let old_indent = original.as_mut().is_some_and(|r| {
            let _ = r.seek(std::io::SeekFrom::Start(0));
            let text = zip::ZipArchive::new(&mut *r).ok().and_then(|mut z| {
                let name = z.file_names().find(|n| n.starts_with("word/settings") && n.ends_with(".xml")).map(str::to_string)?;
                let mut t = String::new();
                z.by_name(&name).ok()?.read_to_string(&mut t).ok()?;
                Some(t)
            });
            let _ = r.seek(std::io::SeekFrom::Start(0));
            super::super::read::old_table_indent(text.as_deref().unwrap_or(""))
        });
        Before { doc, next_ids, orig_num, used_names, used_ids, part_rels, note_parts, document, old_indent }
    }
}

/// What of the original is written again with changes, and what it brought
#[derive(Default)]
pub(super) struct Kept {
    /// `[Content_Types].xml` and the relationships are written again with those of the new parts
    pub ct: Option<String>,
    pub rels: Option<String>,
    pub root_rels: Option<String>,
    pub settings: Option<String>,
    pub core: Option<String>,
    pub has_num: bool,
    pub has_styles: bool,
    /// A font table in the original is kept as it is; ours is added only to a document whose
    /// styles and theme we write
    has_fonts: bool,
    pub add_fonts: bool,
}

impl Kept {
    /// Writes the parts of the original that stay as they are to `zip`
    pub fn carry<R: Read + Seek, W: Write + Seek>(
        new: &NewParts,
        original: Option<R>,
        zip: &mut zip::ZipWriter<W>,
        opts: zip::write::FileOptions<'_, ()>,
    ) -> Result<Kept, String> {
        let NewParts { doc, theme, before, orig_num, media, hdr, ftr, extra, part_needs, note_parts, comments, .. } = *new;
        let mut kept = Kept::default();
        // 今回こちらが作り直す部品の名前(これ以外の joimg は既存画像として持ち越す)
        let regen_media: Vec<String> = media.iter().enumerate()
            .map(|(i, m)| {
                let (ext, _) = image_kind(m);
                format!("word/media/joimg{}.{ext}", i + 1)
            })
            .collect();
        // Parts of the original that a template replaces (its styles and theme).
        // Their relationships and content types go with them, below
        let mut replaced: Vec<String> = Vec::new();
        let mut dropped_vba = false;
        // Word's extension parts of the comments (replies, done state, durable ids, UTC dates)
        // point at paragraph ids of the original comments.xml. When the comments were changed,
        // comments.xml is written again and they would point nowhere, so they are dropped
        let mut drop_cmt_ext = false;
        if let Some(src) = original {
            if let Ok(mut z) = zip::ZipArchive::new(src) {
                if let Ok(mut f) = z.by_name("word/comments.xml") {
                    let mut t = String::new();
                    if f.read_to_string(&mut t).is_ok() {
                        // They stay as long as every paragraph id of the original is still written
                        let was: Vec<String> = super::super::read::parse_comments(&t).values().flat_map(|c| c.para_ids.clone()).filter(|i| !i.is_empty()).collect();
                        let now: std::collections::HashSet<&str> = comments.iter().flat_map(|c| c.para_ids.iter().map(|i| i.as_str())).collect();
                        drop_cmt_ext = was.iter().any(|i| !now.contains(i.as_str()));
                    }
                }
                // `word/styles2.xml`, `word/settings2.xml`: some programs number the parts that there is
                // one of. They get their usual names, and so what was changed is written into them
                let usual: Vec<(String, String)> = {
                    let names: Vec<&str> = z.file_names().collect();
                    names.iter().filter_map(|n| {
                        let stem = n.strip_prefix("word/")?.strip_suffix(".xml")?;
                        let base = stem.trim_end_matches(|c: char| c.is_ascii_digit());
                        let to = format!("word/{base}.xml");
                        let one = ["styles", "settings", "numbering", "comments", "footnotes", "endnotes"].contains(&base) && base != stem;
                        let alone = !names.contains(&to.as_str()) && names.iter().filter(|m| m.strip_prefix("word/").and_then(|m| m.strip_suffix(".xml")).is_some_and(|m| m.trim_end_matches(|c: char| c.is_ascii_digit()) == base)).count() == 1;
                        (one && alone).then(|| (n.to_string(), to))
                    }).flat_map(|(from, to)| {
                        let rels = |n: &str| n.replacen("word/", "word/_rels/", 1) + ".rels";
                        [(rels(&from), rels(&to)), (from, to)]
                    }).collect()
                };
                let rename = |mut text: String, rels: bool| {
                    for (from, to) in usual.iter().filter(|(f, _)| f.ends_with(".xml")) {
                        text = text.replace(&format!("\"/{from}\""), &format!("\"/{to}\""));
                        if rels {
                            text = text.replace(&format!("Target=\"{}\"", &from[5..]), &format!("Target=\"{}\"", &to[5..]));
                        }
                    }
                    text
                };
                for i in 0..z.len() {
                    let mut f = match z.by_index(i) {
                        Ok(f) => f,
                        Err(_) => continue,
                    };
                    let name = match usual.iter().find(|(from, _)| from == f.name()) {
                        Some((_, to)) => to.clone(),
                        None => f.name().to_string(),
                    };
                    // 本文だけがこちらの管轄。他の部品は原本のまま
                    if name == "word/document.xml" {
                        continue;
                    }
                    // A VBA project is not carried (it is never run, and the save says it does
                    // not write it); its relationship and the macro-enabled content type go below
                    if is_vba_part(&name) && !book::macros::keep_vba() {
                        dropped_vba = true;
                        continue;
                    }
                    // テンプレートを渡されたときは、原本のスタイル定義を
                    // 持ち越さずこちらで作り直す(下の styles_from_theme)
                    // **名前は `styles.xml` とは限りません。** 部品の在り処は
                    // 関係が決めるので、`styles2.xml` のような名前も来ます。
                    // 内閣府の document_4 がそれで、こちらの `styles.xml` を
                    // 足してしまい、同じ種類の関係が2つある docx になって
                    // いました(2026-09-01。python-docx が読めません)
                    if name.starts_with("word/numbering") && name.ends_with(".xml") {
                        kept.has_num = true; // 原本の定義を持ち越す(下で作らない)
                    }
                    if name.starts_with("word/fontTable") && name.ends_with(".xml") {
                        kept.has_fonts = true;
                    }
                    // A template brings its own theme, written below with the
                    // styles. Carrying the original's over as well put two
                    // `word/theme/theme1.xml` in the zip, and the save failed
                    if theme.is_some() && name.starts_with("word/theme/") {
                        replaced.push(name);
                        continue;
                    }
                    if name.starts_with("word/styles") && name.ends_with(".xml") {
                        if theme.is_some() {
                            replaced.push(name);
                            continue;
                        }
                        kept.has_styles = true; // 原本の定義を持ち越す(下で作らない)
                    }
                    let mut buf = Vec::new();
                    if f.read_to_end(&mut buf).is_err() {
                        continue;
                    }
                    // このアプリで足したスタイルは、原本の styles.xml へ
                    // **追記だけ**する(core.xml と同じ外科術 — 作り直さない)
                    if name == "word/styles.xml" {
                        let s0 = String::from_utf8_lossy(&buf).to_string();
                        // 原本のスタイルは据え置きですが、**性質を触った物だけ**は
                        // 書き戻します(2026-08-28)。触っていない物は1字も動きません
                        let mut s = patch_style_props(&s0, doc, before.map(|d| d.styles.as_slice()));
                        let add = super::super::write_styles::new_styles_xml(doc, &s, orig_num);
                        if !add.is_empty() {
                            if let Some(pnt) = s.rfind("</w:styles>") {
                                s.insert_str(pnt, &add);
                            }
                        }
                        if s != s0 {
                            zip.start_file(name, opts).map_err(|e| e.to_string())?;
                            zip.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
                            continue;
                        }
                    }
                    // The lists this writer adds (a mark picked in the gallery) go into the numbering part
                    // of the original, after its own definitions
                    if name.starts_with("word/numbering") && name.ends_with(".xml") && orig_num {
                        let specs = list_specs(doc);
                        if !specs.is_empty() || !doc.box_lists.is_empty() {
                            let s0 = String::from_utf8_lossy(&buf).to_string();
                            let s = numbering_add_specs(&s0, &specs, ORIG_NEXT.with(|c| c.get()));
                            let s = numbering_with_box_lists(&s, &doc.box_lists);
                            zip.start_file(name, opts).map_err(|e| e.to_string())?;
                            zip.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
                            continue;
                        }
                    }
                    if name == "[Content_Types].xml" {
                        kept.ct = Some(rename(String::from_utf8_lossy(&buf).to_string(), false));
                        continue;
                    }
                    if name == "word/_rels/document.xml.rels" {
                        kept.rels = Some(rename(String::from_utf8_lossy(&buf).to_string(), true));
                        continue;
                    }
                    // 設定(ページの色・ハイフネーション)は織り込んで書き直す
                    if name == "word/settings.xml" {
                        kept.settings = Some(String::from_utf8_lossy(&buf).to_string());
                        continue;
                    }
                    // 文書の情報。作成者などを織り込んで書き直す
                    if name == "docProps/core.xml" {
                        kept.core = Some(String::from_utf8_lossy(&buf).to_string());
                        continue;
                    }
                    if name == "_rels/.rels" {
                        kept.root_rels = Some(String::from_utf8_lossy(&buf).to_string());
                        continue;
                    }
                    if drop_cmt_ext
                        && matches!(name.as_str(), "word/commentsExtended.xml" | "word/commentsIds.xml" | "word/commentsExtensible.xml")
                    {
                        continue;
                    }
                    // コメントを持っているなら comments.xml はこちらが作り直す
                    if name == "word/comments.xml" && !comments.is_empty() {
                        continue;
                    }
                    // The notes, and the relationships of the parts written here, are written below
                    if note_parts.iter().any(|(n, _)| *n == name) || part_needs.iter().any(|(n, _)| rels_path(n) == name) {
                        continue;
                    }
                    // 今回作り直す画像の実体だけは持ち越さない(二重に持たない)。
                    // 開き直した後の joimg は「既存の画像」なので、普通に持ち越す
                    if regen_media.contains(&name) {
                        continue;
                    }
                    // 作り直すヘッダー・フッターの部品も持ち越さない(後で書く)
                    if hdr.as_ref().is_some_and(|(n, _)| *n == name)
                        || ftr.as_ref().is_some_and(|(n, _)| *n == name)
                        || extra.iter().any(|(n, _)| *n == name)
                    {
                        continue;
                    }
                    zip.start_file(name, opts).map_err(|e| e.to_string())?;
                    zip.write_all(&buf).map_err(|e| e.to_string())?;
                }
            }
        }

        if drop_cmt_ext {
            if let Some(r) = kept.rels.as_mut() {
                *r = drop_relationships(r, &["/commentsExtended\"", "/commentsIds\"", "/commentsExtensible\""]);
            }
            if let Some(ct) = kept.ct.as_mut() {
                for n in ["commentsExtended", "commentsIds", "commentsExtensible"] {
                    *ct = drop_override(ct, &format!("/word/{n}.xml"));
                }
            }
        }

        if dropped_vba {
            if let Some(r) = kept.rels.as_mut() {
                *r = drop_relationships(r, &["/vbaProject\"", "/vbaData\""]);
            }
        }

        // The original's relationships to the styles and theme a template
        // replaced, and their content types, go too. Left in, the relationship
        // to a `styles2.xml` pointed at a part no longer there, and ours was not
        // added because one of that type was already present
        if !replaced.is_empty() {
            if let Some(r) = kept.rels.as_mut() {
                *r = drop_relationships(r, &["/styles\"", "/stylesWithEffects\"", "/theme\""]);
            }
            if let Some(ct) = kept.ct.as_mut() {
                for name in &replaced {
                    *ct = drop_override(ct, &format!("/{name}"));
                }
            }
        }

        // The font table goes with the theme we write: it gives Word the other
        // names of the theme's fonts (ECMA-376 Part 1, 17.8.3.1 altName)
        kept.add_fonts = !kept.has_styles
            && !kept.has_fonts
            && !kept.rels.as_deref().is_some_and(|r| r.contains("/fontTable\""));
        Ok(kept)
    }
}
