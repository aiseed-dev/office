//! What `settings.xml`, the theme and the defaults of `styles.xml` say about a docx

use super::*;

/// The settings of the document (`settings.xml`)
pub(super) fn settings(doc: &mut Document, sxml: &str) {
    // 注の番号の書式(settings.xml)。**docx の既定はここが知っている** —
    // 黙っていれば脚注は算用数字、**文末脚注はローマ数字の小文字**
    // (Word も LibreOffice もそうする。模型側の既定は算用数字なので、
    //  文末脚注ぶんはここで入れ直す)
    doc.footnote_fmt = note_num_fmt(sxml, "footnotePr")
        .unwrap_or(typeset::NoteNumFmt::Decimal);
    doc.endnote_fmt = note_num_fmt(sxml, "endnotePr")
        .unwrap_or(typeset::NoteNumFmt::LowerRoman);
    if let Some(i) = sxml.find("<w:autoHyphenation") {
        let head = &sxml[i..(i + 60).min(sxml.len())];
        doc.hyphenate = !(head.contains("w:val=\"0\"") || head.contains("w:val=\"false\""));
    }
    // 行末の空白を折り返す設定(無ければ Word は紙の端を越えても置く)
    doc.wrap_trail_spaces = sxml.contains("<w:wrapTrailSpaces");
    doc.kinsoku_rules = kinsoku_rules_in(sxml);
    doc.balance_sbcs = sxml.contains("<w:balanceSingleByteDoubleByteWidth");
    // 段落の「自動」の空きを 5pt にする設定(無ければ HTML 流の 14pt)
    if let Some(i) = sxml.find("<w:doNotUseHTMLParagraphAutoSpacing") {
        let head = &sxml[i..(i + 80).min(sxml.len())];
        let e = head.find('>').unwrap_or(head.len());
        let head = &head[..e];
        doc.no_html_auto_space =
            !(head.contains("w:val=\"0\"") || head.contains("w:val=\"false\""));
    }
    // 句読点の詰め(`w:characterSpacingControl`)。無ければ Word の既定
    // (doNotCompress)。日本語の Word は compressPunctuation を書きます
    if let Some(i) = sxml.find("<w:characterSpacingControl") {
        let head = &sxml[i..(i + 80).min(sxml.len())];
        doc.compress_punct = head.contains("compressPunctuation");
    }
    // Recording of changes (17.15.1.90 `w:trackRevisions`, a CT_OnOff: on unless its value is false)
    if let Some(i) = sxml.find("<w:trackRevisions") {
        let head = &sxml[i..];
        let e = head.find('>').unwrap_or(head.len());
        let head = &head[..e];
        doc.docx_settings.track_revisions = !(head.contains("w:val=\"0\"") || head.contains("w:val=\"false\"") || head.contains("w:val=\"off\""));
    }
    // 文書の保護(readOnly 等)。enforcement が切られていれば保護ではない。
    // Its other attributes (17.15.1.29: the algorithm, the hash and the salt of the password,
    // the spin count) are kept, so that saving does not drop the password
    if let Some(i) = sxml.find("<w:documentProtection") {
        let head = &sxml[i..];
        let e = head.find('>').unwrap_or(head.len());
        let head = &head[..e];
        let off = head.contains("w:enforcement=\"0\"")
            || head.contains("w:enforcement=\"false\"");
        if !off {
            let mut edit = None;
            let mut rest = Vec::new();
            let mut t = head.trim_start_matches("<w:documentProtection");
            while let Some(eq) = t.find("=\"") {
                let name = t[..eq].trim().to_string();
                let v0 = eq + 2;
                let Some(v1) = t[v0..].find('"').map(|j| j + v0) else { break };
                let val = t[v0..v1].to_string();
                t = &t[v1 + 1..];
                match name.as_str() {
                    "w:edit" => edit = Some(val),
                    "w:enforcement" => {}
                    _ => rest.push((name, val)),
                }
            }
            if let Some(edit) = edit {
                doc.protection = Some(edit);
                doc.docx_settings.protection_pw = rest;
            }
        }
    }
}

/// **テーマの配色。** 図形の色はここの名前で書いてあります
pub(super) fn theme(doc: &mut Document, th: &str, script: Option<&'static str>) {
    doc.theme_colors = crate::theme::clr_scheme(th);
    doc.theme_line_pt = crate::theme::ln_style_lst(th);
    // Styles that name their fonts through the theme
    for s in doc.styles.iter_mut() {
        let major = |t: &Option<String>| t.as_deref().is_some_and(|t| t.starts_with("major"));
        if s.look.font_latin.is_none() && s.look.font_theme.is_some() {
            s.look.font_latin = theme_face(th, major(&s.look.font_theme), None, false);
        }
        // A style that names only a Latin theme font leaves the East
        // Asian font to the style it is based on (ECMA-376 17.3.2.26:
        // an attribute that is not present keeps the previous level's
        // value). Taking the Latin face here set the name of Word's
        // letterhead in Arial, measured at half an em a character, and
        // its underline stopped under the first two characters
        // (2026-09-29)
        if s.look.font.is_none() {
            if let Some(t) = s.look.font_theme_ea.clone() {
                s.look.font = theme_ref_face(th, &t, script);
            }
        }
    }
}

/// The defaults of the document (`w:docDefaults` of `styles.xml`)
pub(super) fn doc_defaults(doc: &mut Document, styles: &str, theme: &str, script: Option<&'static str>) {
    let Some(i) = styles.find("docDefaults") else { return };
    default_look(doc, &styles[i..]);
    let head = &styles[i..(i + 600).min(styles.len())];
    default_faces(doc, head, theme, script);
    // 既定の大きさも同じ場所(w:sz)。読まないと、無指定の run を
    // 画面・紙に写すときの基準が文書の言い分とずれる
    if let Some(j) = head.find("<w:sz ") {
        if let Some(k) = head[j..].find("w:val=\"") {
            let s = j + k + 7;
            if let Some(e) = head[s..].find('"') {
                if let Ok(h) = head[s..s + e].parse::<f32>() {
                    doc.size_pt = Some(h / 2.0);
                }
            }
        }
    }
}

/// **層1。** この節が言うことは、スタイルより下・層0より上です。
/// 字の大きさ・段落後の空き・行間を読みます。python-docx の型紙は
/// 11pt・段落後 10pt・行間 1.15 を書きます
fn default_look(doc: &mut Document, styles: &str) {
    if let Some(e) = styles.find("</w:docDefaults>") {
        let inner_xml = &styles[..e];
        let tag = |from: &str, name: &str| -> Option<String> {
            let n = from.find(name)?;
            let k = n + from[n..].find('>')?;
            Some(from[n..k].to_string())
        };
        // 札の中の属性を引く(この節だけの小さな道具)
        let attrs = |t: &str, key: &str| -> Option<String> {
            let pat = format!("{key}=\"");
            let i = t.find(&pat)? + pat.len();
            let e = t[i..].find('"')? + i;
            Some(t[i..e].to_string())
        };
        // 字の大きさは `w:rPrDefault` の中の `w:sz`(2分の1 pt)
        if let Some(rp) = inner_xml.find("<w:rPrDefault").and_then(|n| {
            inner_xml[n..].find("</w:rPrDefault>").map(|e| &inner_xml[n..n + e])
        }) {
            if let Some(t) = tag(rp, "<w:sz ") {
                if let Some(Ok(h)) = attrs(&t, "w:val").map(|v| v.parse::<f32>()) {
                    doc.size_pt = Some(h / 2.0);
                }
            }
            // **The document's own text colour** (`w:color`, ECMA-376
            // 17.3.2.6). It reaches a run that no style gives a colour.
            // Word's executive summary template says `595959` here, and
            // its body text came out black (2026-09-21)
            if let Some(t) = tag(rp, "<w:color ") {
                doc.color = attrs(&t, "w:val").filter(|v| !v.is_empty() && v != "auto");
            }
            // Font kerning from this size up (`w:kern`, half-points,
            // ECMA-376 17.3.2.19). Recent Word templates say 2 here
            if let Some(t) = tag(rp, "<w:kern ") {
                doc.kern = attrs(&t, "w:val").and_then(|v| v.parse::<f32>().ok()).map(|h| h / 2.0);
            }
            // The default languages (`w:lang`, 17.3.2.20): Latin text, East Asian text and
            // complex script text
            if let Some(t) = tag(rp, "<w:lang ") {
                let get = |k: &str| attrs(&t, k).and_then(|v| lang_tag(&v));
                doc.lang_default = typeset::DocLang {
                    val: get("w:val"),
                    east_asia: get("w:eastAsia"),
                    bidi: get("w:bidi"),
                };
            }
        }
        // 段落の空きと行間は `w:pPrDefault` の中の `w:spacing`
        if let Some(pp) = inner_xml.find("<w:pPrDefault").and_then(|n| {
            inner_xml[n..].find("</w:pPrDefault>").map(|e| &inner_xml[n..n + e])
        }) {
            if let Some(t) = tag(pp, "<w:spacing") {
                // twip の 20 分の1が pt
                if let Some(Ok(v)) = attrs(&t, "w:after").map(|v| v.parse::<f32>()) {
                    doc.space_after_pt = Some(v / 20.0);
                }
                // 240 が1行(docx の決め)。`w:lineRule` が auto のときだけ倍率
                if attrs(&t, "w:lineRule").as_deref() == Some("auto") {
                    if let Some(Ok(v)) = attrs(&t, "w:line").map(|v| v.parse::<f32>()) {
                        doc.line_spacing = Some(v / 240.0);
                    }
                }
            }
            // The default indents (`w:ind`, ECMA-376 17.3.1.12)
            if let Some(t) = tag(pp, "<w:ind") {
                let v = |k: &str| attrs(&t, k).and_then(|v| v.parse::<i32>().ok());
                doc.ind_default = typeset::StyleParaLook {
                    left_twips: v("w:left").or_else(|| v("w:start")),
                    right_twips: v("w:right").or_else(|| v("w:end")),
                    first_line_twips: v("w:firstLine").or_else(|| v("w:hanging").map(|h| -h)),
                    ..Default::default()
                };
            }
            // The line breaking rules and the direction of the default
            // paragraph (`w:kinsoku`, `w:wordWrap`, `w:overflowPunct`, ...)
            let fl = flags_in(pp);
            if fl != typeset::ParaFlags::default() {
                doc.ind_default.flags = fl;
            }
            // 揃え(`w:jc`)。Word の入場券の型紙は中央寄せと言います
            if let Some(t) = tag(pp, "<w:jc ") {
                doc.align = match attrs(&t, "w:val").as_deref() {
                    Some("center") => Some(typeset::Align::Center),
                    Some("right") | Some("end") => Some(typeset::Align::Right),
                    Some("both") => Some(typeset::Align::Justify),
                    Some("distribute") => Some(typeset::Align::Distribute),
                    _ => None,
                };
            }
        }
    }
}

/// The default faces, East Asian and Latin
fn default_faces(doc: &mut Document, head: &str, theme: &str, script: Option<&'static str>) {
    // **書体は <w:rFonts> の中だけから読む。** docDefaults には
    // <w:lang w:val="en-US" w:eastAsia="en-US"/> のような**言語**の指定も
    // 並んでいて、頭からの文字列検索だと言語の札を書体として拾う
    // (python-docx の既定の styles.xml で実際に踏んだ — 画面に
    // 「書体『en-US』が無い」と出ていた)
    let rfonts = head
        .find("<w:rFonts")
        .and_then(|j| head[j..].find('>').map(|e| &head[j..j + e]));
    if let Some(tag) = rfonts {
        for key in ["w:eastAsia=\"", "w:ascii=\""] {
            if let Some(j) = tag.find(key) {
                let s = j + key.len();
                if let Some(e) = tag[s..].find('"') {
                    doc.font = Some(tag[s..s + e].to_string());
                    doc.font_east_stated = key.starts_with("w:eastAsia");
                    break;
                }
            }
        }
        if tag.contains("w:eastAsiaTheme=\"") {
            doc.font_east_stated = true;
        }
        // 欧文の既定(`w:ascii`)は別に持つ
        if let Some(j) = tag.find("w:ascii=\"") {
            let s = j + "w:ascii=\"".len();
            if let Some(e) = tag[s..].find('"') {
                if e > 0 {
                    doc.font_latin = Some(tag[s..s + e].to_string());
                }
            }
        }
        // 名前が直に無く、テーマ名(minorEastAsia など)で書いてある docx は
        // theme1.xml の fontScheme を引いて名前にする。python-docx の既定が
        // この形(w:asciiTheme="minorHAnsi")
        // `w:ascii`/`w:asciiTheme` and `w:eastAsia`/`w:eastAsiaTheme`
        // name two faces, not one (ECMA-376 17.3.2.26), so the Latin
        // face is looked up even when the East Asian one is already
        // known. The invoice template 449fdde7 writes
        // `w:eastAsia="Times New Roman" w:asciiTheme="minorHAnsi"`,
        // and taking only the first meant 401 of its 545 characters
        // were drawn in Times New Roman where Word draws Century
        // Gothic (2026-09-21)
        if (doc.font.is_none() || doc.font_latin.is_none()) && tag.contains("Theme=\"") {
            // The East Asian default follows the value of
            // `w:eastAsiaTheme`, which may name the Latin face
            // (see [`theme_ref_face`]). Without that attribute the
            // East Asian face of the same set is taken: `<a:ea>`
            // first, else the `<a:font script="…">` entry that
            // `w:themeFontLang w:eastAsia` names (see [`theme_script`]),
            // else `<a:latin>`
            let ea_ref = {
                let k = "w:eastAsiaTheme=\"";
                tag.find(k).map(|j| j + k.len()).and_then(|s| {
                    tag[s..].find('"').map(|e| tag[s..s + e].to_string())
                })
            };
            if doc.font.is_none() {
                doc.font = match ea_ref.as_deref().filter(|t| !t.is_empty()) {
                    Some(t) => theme_ref_face(theme, t, script),
                    None => theme_face(theme, tag.contains("Theme=\"major"), script, true),
                };
            }
            // The Latin face of the same theme set, for ASCII runs that
            // name no font. With only `doc.font` (the East Asian face,
            // ＭＳ Ｐゴシック from the Jpan entry of an English theme)
            // the lines of Word's memo template were 15% too tall:
            // Garamond is 1.125 em, ＭＳ Ｐゴシック 1.292 (2026-09-19)
            if doc.font_latin.is_none() && tag.contains("asciiTheme=\"") {
                let major = tag.contains("asciiTheme=\"major");
                doc.font_latin = theme_face(theme, major, None, false);
            }
        }
    }
}
