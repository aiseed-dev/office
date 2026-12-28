//! The parts that hold the workbook together: the content types, the workbook itself with its
//! relationships, the theme, and the parts only this program reads

use super::*;

/// What `[Content_Types].xml` has to declare
pub(super) struct Types<'a> {
    pub book: &'a Book,
    /// That of the original
    pub orig: Option<&'a str>,
    /// The declarations of the sheets
    pub sheets: &'a str,
    /// The pictures and the parts that are new in the file
    pub media: &'a [(String, Vec<u8>)],
    pub fresh: &'a [(String, String)],
    /// Whether a sheet has a legacy drawing of the original
    pub vml: bool,
    /// Whether a formula is a dynamic array
    pub dynamic: bool,
    /// Whether `docProps/core.xml` is new
    pub core: bool,
    /// The declarations of the pivot tables
    pub pivots: &'a str,
}

impl Types<'_> {
    /// `gone` says whether a part of the original is not in the file any more
    pub fn xml(&self, gone: impl Fn(&str) -> bool) -> String {
        let book = self.book;
        let has_custom = !book.props.custom.is_empty();
        let mut ct = match self.orig {
            Some(s) => s.to_string(),
            None => CT.replace("__SHEETS__", self.sheets),
        };
        // The main type follows the extension being saved to: macro-enabled for .xlsm and .xltm,
        // an ordinary workbook otherwise (the project is not written there)
        ct = book::macros::retarget_main_type(&ct);
        // The declarations of the tables are made again (no empty one is left when there are
        // fewer). The sheets' too: the part numbers of the original may have gaps (removed
        // parts) while this writes sheet1..N in order, so carrying the original declarations
        // would miss parts that exist and declare ones that do not. The attribute order of an
        // `Override` is free (many writers put `ContentType` first), so they are found by
        // `PartName`, not by the text; a part declared twice makes Excel refuse the file.
        ct = remove_overrides(&ct, |part| {
            // The declaration of a VBA project that is not written
            (is_vba_part(part) && !book::macros::keep_vba())
                || part.starts_with("/xl/tables/")
                || part == "/xl/metadata.xml"
                || gone(part.trim_start_matches('/'))
                || (self.orig.is_some()
                    && (part.starts_with("/xl/worksheets/")
                        // The original theme's declaration goes with its part (above)
                        || (part.starts_with("/xl/theme/") && is_book_theme(part.trim_start_matches('/')))))
        });
        if self.orig.is_some() {
            // 宣言の並び順は問われないので最後へ足す
            if let Some(p) = ct.rfind("</Types>") {
                ct.insert_str(p, self.sheets);
            }
        }
        let n_tables: usize = book.sheets.iter().map(|s| s.tables.len()).sum();
        let has_comments = book.sheets.iter().any(|s| !s.comments.is_empty());
        let mut add = String::new();
        // 共有文字列の宣言。**必ず書く部品なので必ず宣言する** —
        // 原本(openpyxl 産など)に無いことがあり、持ち越しだけでは漏れる
        // (関係の側と対。2026-08-13)
        if !ct.contains("/xl/sharedStrings.xml") {
            add.push_str(r#"<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>"#);
        }
        if self.dynamic {
            add.push_str(METADATA_CT);
        }
        for n in 1..=n_tables {
            add.push_str(&format!(
                r#"<Override PartName="/xl/tables/table{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/>"#
            ));
        }
        if (has_comments || self.vml) && !ct.contains("Extension=\"vml\"") {
            add.push_str(r#"<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>"#);
        }
        for (i, sh) in book.sheets.iter().enumerate() {
            let part = format!("/xl/comments{}.xml", i + 1);
            if !sh.comments.is_empty() && !ct.contains(&part) {
                add.push_str(&format!(r#"<Override PartName="{part}" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml"/>"#));
            }
            // スレッドの本体。**古い写しと同じ回で宣言する**
            let tpart = format!("/xl/threadedComments/threadedComment{}.xml", i + 1);
            if !sh.comments.is_empty() && !ct.contains(&tpart) {
                add.push_str(&format!(r#"<Override PartName="{tpart}" ContentType="application/vnd.ms-excel.threadedcomments+xml"/>"#));
            }
        }
        // 挿した画像の部品の宣言(絵の拡張子と、新しく作った drawing)
        for f in book::image_format::ALL {
            if self.media.iter().any(|(n, _)| n.ends_with(&format!(".{}", f.ext))) && !ct.contains(&format!("Extension=\"{}\"", f.ext)) {
                add.push_str(&format!(r#"<Default Extension="{}" ContentType="{}"/>"#, f.ext, f.mime));
            }
        }
        for (name, _) in self.fresh {
            if name.starts_with("xl/drawings/drawingC") && name.ends_with(".xml") {
                add.push_str(&format!(
                    r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/>"#
                ));
            }
            if name.starts_with("xl/charts/chartC") && name.ends_with(".xml") {
                add.push_str(&format!(
                    r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/>"#
                ));
            }
        }
        if !ct.contains("/xl/theme/theme1.xml") {
            add.push_str(r#"<Override PartName="/xl/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#);
        }
        if has_comments && !ct.contains("/xl/persons/person.xml") {
            add.push_str(r#"<Override PartName="/xl/persons/person.xml" ContentType="application/vnd.ms-excel.person+xml"/>"#);
        }
        if self.core && !ct.contains("core-properties") {
            add.push_str(r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
        }
        // カスタムプロパティの宣言。**消えたときは宣言も畳む**(部品の無い
        // 宣言は Excel の修復を呼ぶ)。持ち越しでない CT にも同じ手で足りる
        let ct_has_custom = ct.contains("/docProps/custom.xml");
        if has_custom && !ct_has_custom {
            add.push_str(CUSTOM_CT);
        } else if !has_custom && ct_has_custom {
            if let Some(i) = ct.find(r#"<Override PartName="/docProps/custom.xml""#) {
                if let Some(j) = ct[i..].find("/>") {
                    ct.replace_range(i..i + j + 2, "");
                }
            }
        }
        add.push_str(self.pivots);
        if !add.is_empty() {
            if let Some(p) = ct.rfind("</Types>") {
                ct.insert_str(p, &add);
            }
        }
        ct
    }
}

/// The parts of this program: the history of changes, the settings of pivot tables of an earlier
/// version, and the sizes of the spills
pub(super) fn own_parts(put: &mut Put<'_>, book: &Book) -> Result<(), String> {
    // **ブックには Python を一切書かない**(発注者確定 2026-08-09:
    // データとプログラムを1つのファイルにしない — xlsm の逆)。
    // 関数(UDF)も手続きも plugins の .py にある。古いブックから読んだ
    // コードは保存で消える(開くときの報告でそう言う。取り出しは @export)
    // 変更履歴(独自部品 xl/joChanges.xml)。Excel は読まない — 正直な劣化
    if !book.changes.is_empty() {
        let mut cx = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<joChanges>",
        );
        for c in &book.changes {
            cx.push_str(&format!(
                "<c who=\"{}\" when=\"{}\" sheet=\"{}\" at=\"{}\" before=\"{}\" after=\"{}\"/>",
                esc(&c.who), esc(&c.when), esc(&c.sheet), c.at.a1(),
                esc(&c.before), esc(&c.after)
            ));
        }
        cx.push_str("</joChanges>");
        put("xl/joChanges.xml", &cx)?;
    }
    // A pivot table is written as the standard parts above. One that cannot be (its cells are
    // from an earlier version) keeps its settings in our own part until it is refreshed
    let own: Vec<&book::PivotDef> = book.pivots.iter().filter(|d| !super::super::pivot::has_parts(d)).collect();
    if !own.is_empty() {
        let mut px = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<joPivot>",
        );
        for d in own {
            px.push_str(&format!(
                "<pivot sheet=\"{}\" src=\"{}:{}\" dest=\"{}\" h=\"{}\" w=\"{}\" value=\"{}\" agg=\"{}\" totals=\"{}\" subtotals=\"{}\" blank=\"{}\" compact=\"{}\" style=\"{}\" name=\"{}\" chart=\"{}\">",
                esc(&d.sheet),
                d.src.0.a1(),
                d.src.1.a1(),
                d.dest.a1(),
                d.size.0,
                d.size.1,
                esc(&d.value),
                esc(&d.agg),
                d.totals as u8,
                d.subtotals as u8,
                d.blank_rows as u8,
                d.compact as u8,
                esc(&d.style),
                esc(&d.name),
                d.chart_at.map(|p| p.a1()).unwrap_or_default(),
            ));
            if !d.source.is_empty() || !d.source_name.is_empty() {
                px.push_str(&format!("<from sheet=\"{}\" name=\"{}\"/>", esc(&d.source), esc(&d.source_name)));
            }
            for r in &d.rows_sel {
                px.push_str(&format!("<r>{}</r>", esc(r)));
            }
            for c in &d.cols_sel {
                px.push_str(&format!("<c>{}</c>", esc(c)));
            }
            for (f, vs) in &d.hide {
                px.push_str(&format!("<f name=\"{}\">", esc(f)));
                for v in vs {
                    px.push_str(&format!("<v>{}</v>", esc(v)));
                }
                px.push_str("</f>");
            }
            // 値のフィルターとグループ化(第2版)
            if let Some((op, th)) = &d.vfilter {
                px.push_str(&format!("<vf op=\"{}\" v=\"{}\"/>", esc(op), th));
            }
            for (f, unit) in &d.group_by {
                px.push_str(&format!("<g name=\"{}\" unit=\"{}\"/>", esc(f), esc(unit)));
            }
            if !d.sort.is_empty() {
                px.push_str(&format!("<so v=\"{}\"/>", esc(&d.sort)));
            }
            if !d.show_as.is_empty() {
                px.push_str(&format!("<sa v=\"{}\"/>", esc(&d.show_as)));
            }
            px.push_str("</pivot>");
        }
        px.push_str("</joPivot>");
        put("xl/joPivot.xml", &px)?;
    }
    if book.sheets.iter().any(|s| !s.spills.is_empty()) {
        let mut sx = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<joSpill>",
        );
        for s in &book.sheets {
            for (at, (h, w)) in &s.spills {
                sx.push_str(&format!(
                    "<s sheet=\"{}\" at=\"{}\" h=\"{h}\" w=\"{w}\"/>",
                    esc(&s.name),
                    at.a1()
                ));
            }
        }
        sx.push_str("</joSpill>");
        put("xl/joSpill.xml", &sx)?;
    }
    Ok(())
}

/// The relationships of the package and the workbook of a file that has no original
pub(super) fn new_workbook(
    put: &mut Put<'_>,
    book: &Book,
    ids: &[u32],
    pivot_out: &super::super::pivot::Out,
    core_fresh: bool,
    dyn_any: bool,
) -> Result<(), String> {
    let mut add = String::new();
    if core_fresh {
        add.push_str(CORE_REL);
    }
    if !book.props.custom.is_empty() {
        add.push_str(CUSTOM_REL);
    }
    put("_rels/.rels", &RELS.replace("</Relationships>", &format!("{add}</Relationships>")))?;

    let sheets_xml: String = book.sheets.iter().enumerate()
        .map(|(i, s)| format!(r#"<sheet name="{}" sheetId="{}"{} r:id="rId{}"/>"#,
                              esc(&s.name), ids[i],
                              match (s.hidden, s.very_hidden) {
                                  (true, true) => r#" state="veryHidden""#,
                                  (true, false) => r#" state="hidden""#,
                                  _ => "",
                              },
                              i + 1))
        .collect();
    put("xl/workbook.xml", &format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="{NS}" xmlns:r="{RNS}">{}<sheets>{sheets_xml}</sheets>{}{}{}</workbook>"#,
        // 保護(スキーマでは sheets の前)。読み取り専用のお願いと、
        // ブックの構造の保護。**鍵は書きません** — 掛けた振りをしない
        // (2026-08-30。原本を持ち越す道にだけ足して、こちらを忘れました)
        match (book.lock_structure, book.read_only_rec, book.lock_key.as_ref().filter(|k| !k.xlsx.is_empty())) {
            (false, false, None) => String::new(),
            (l, r, k) => format!(
                "<workbookProtection{}{}{}/>",
                if l { r#" lockStructure="1""# } else { "" },
                if r { r#" readOnlyRecommended="1""# } else { "" },
                workbook_key_attrs(k),
            ),
        },
        defined_names_xml(book),
        // 手動計算をファイルに残す(自動は既定なので書かない)
        calc_pr_xml(book).as_str(),
        if pivot_out.caches.is_empty() {
            String::new()
        } else {
            format!("<pivotCaches>{}</pivotCaches>", pivot_out.caches)
        }))?;

    let wrels: String = (1..=book.sheets.len())
        .map(|i| format!(r#"<Relationship Id="rId{i}" Type="{RNS}/worksheet" Target="worksheets/sheet{i}.xml"/>"#))
        .collect();
    put("xl/_rels/workbook.xml.rels", &format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{wrels}<Relationship Id="rIdSS" Type="{RNS}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rIdST" Type="{RNS}/styles" Target="styles.xml"/>{}{}{}{}</Relationships>"#,
        // **テーマの部品を書く時だけ、テーマへの関係を書く。** 部品が無いのに
        // 関係だけがあると、Excel はファイルが壊れていると見て開かない
        // (2026-09-08、Mac の Excel で確かめた。警告を止めた状態では黙って
        // 開かず、修復の問い合わせを出す)。LibreOffice と openpyxl は
        // 見過ごすので、Excel を相手にするまで気付かなかった
        r#"<Relationship Id="rIdTH" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/>"#,
        // 人の一覧の部品を書くなら、その関係も(上の PERSON_REL の説明)
        if has_persons(book) { PERSON_REL } else { "" },
        if dyn_any { METADATA_REL } else { "" },
        pivot_out.book_rels))?;
    Ok(())
}

/// The theme's colours: the ones read, a new set after a change of
/// palette, and the default for a book that has none. Always written, so
/// the colours a cell or a table style takes from the theme are the ones
/// officework draws, whatever an Excel would take for a book without a
/// theme (Excel 16.0.20430 takes its 2023 theme, older ones the 2013 one)
pub(super) fn theme(book: &Book, orig: Option<&str>) -> String {
    match orig {
        // Same colours as the model: the original, as it was
        Some(o) if super::super::theme::parse(o) == book.theme => o.to_string(),
        // Other colours: the original with its colour scheme replaced
        Some(o) => {
            let new = super::super::theme::to_xml(&book.theme);
            let span = |t: &str| -> Option<(usize, usize)> {
                let a = t.find("<a:clrScheme")?;
                let z = t[a..].find("</a:clrScheme>")? + a + "</a:clrScheme>".len();
                Some((a, z))
            };
            match (span(o), span(&new)) {
                (Some((a, z)), Some((the_name, nz))) => format!("{}{}{}", &o[..a], &new[the_name..nz], &o[z..]),
                _ => new,
            }
        }
        None => super::super::theme::to_xml(&book.theme),
    }
}
