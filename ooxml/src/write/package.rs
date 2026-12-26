//! The parts that hold a docx together: the content types, the relationships, the document
//! information, the styles and the settings

use super::*;

/// The parts a save writes, beside the text
#[derive(Clone, Copy)]
pub(super) struct NewParts<'a> {
    pub doc: &'a Document,
    /// The template
    pub theme: Option<&'a typeset::theme::Theme>,
    /// The document as the original holds it, and whether the original has a numbering part
    pub before: Option<&'a Document>,
    pub orig_num: bool,
    /// The pictures of the text
    pub media: &'a [std::sync::Arc<Vec<u8>>],
    /// The last section's header and footer, and the other ones that changed: name and XML
    pub hdr: &'a Option<(String, String)>,
    pub ftr: &'a Option<(String, String)>,
    pub extra: &'a [(String, String)],
    /// What those parts and the notes need, by the name of the part
    pub part_needs: &'a [(String, PartNeeds)],
    pub note_parts: &'a [(String, String)],
    /// The headers and footers that are in no part of the original
    pub new_hf: &'a [super::super::write_hf::NewPart],
    pub comments: &'a [Comment],
    /// Whether footnotes and endnotes were added
    pub notes: bool,
    pub endnotes: bool,
    /// Whether the text needs a numbering part
    pub lists: bool,
    /// Whether the settings have to say something the model holds
    pub settings: bool,
    pub even_odd: bool,
    pub is_new: bool,
    /// Whether the document has information (author, title, …)
    pub props: bool,
    pub body: &'a str,
}

impl NewParts<'_> {
    /// `[Content_Types].xml`。挿した画像の拡張子とヘッダー・フッターの宣言が無ければ足す
    pub fn content_types(&self, kept: &mut Kept) -> String {
        let NewParts { media, hdr, ftr, part_needs, new_hf, comments, notes, endnotes, lists, settings, props, .. } = *self;
        // The main type follows the extension being saved to: macro-enabled for .docm and .dotm,
        // an ordinary document otherwise (the project is not written there)
        let mut ct = book::macros::retarget_main_type(&kept.ct.take().unwrap_or_else(|| CONTENT_TYPES.to_string()));
        let mut add = String::new();
        let hf_pics = part_needs.iter().flat_map(|(_, m)| &m.media).chain(new_hf.iter().flat_map(|x| &x.needs.media));
        for m in media.iter().chain(hf_pics) {
            let (ext, ty) = image_kind(m);
            let decl = format!(r#"<Default Extension="{ext}" ContentType="{ty}"/>"#);
            if !ct.contains(&format!("Extension=\"{ext}\"")) && !add.contains(&decl) {
                add.push_str(&decl);
            }
        }
        for (name, ty) in [
            (hdr.as_ref().map(|(n, _)| n.as_str()),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"),
            (ftr.as_ref().map(|(n, _)| n.as_str()),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"),
            (settings
                .then_some("word/settings.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"),
            ((!comments.is_empty()).then_some("word/comments.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"),
            (notes.then_some("word/footnotes.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"),
            (endnotes.then_some("word/endnotes.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"),
            ((props || kept.core.is_some()).then_some("docProps/core.xml"),
             "application/vnd.openxmlformats-package.core-properties+xml"),
            ((lists && !kept.has_num).then_some("word/numbering.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"),
            ((!kept.has_styles).then_some("word/styles.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"),
            ((!kept.has_styles).then_some("word/theme/theme1.xml"),
             "application/vnd.openxmlformats-officedocument.theme+xml"),
            (kept.add_fonts.then_some("word/fontTable.xml"),
             "application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"),
        ] {
            let Some(name) = name else { continue };
            if !ct.contains(&format!("PartName=\"/{name}\"")) {
                add.push_str(&format!(
                    r#"<Override PartName="/{name}" ContentType="{ty}"/>"#));
            }
        }
        for x in new_hf {
            let ty = if x.footer { "footer" } else { "header" };
            if !ct.contains(&format!("PartName=\"/{}\"", x.name)) {
                add.push_str(&format!(
                    r#"<Override PartName="/{}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{ty}+xml"/>"#,
                    x.name
                ));
            }
        }
        if !add.is_empty() {
            if let Some(p) = ct.rfind("</Types>") {
                ct.insert_str(p, &add);
            }
        }
        ct
    }

    /// `_rels/.rels`
    pub fn root_rels(&self, kept: &mut Kept) -> String {
        let mut rr = kept.root_rels.take().unwrap_or_else(|| ROOT_RELS.to_string());
        // Checked by the relationship's type: Office writes the target as
        // `/docProps/core.xml`, and a check on the relative form added a
        // second core-properties relationship (2026-09-29)
        if (self.props || kept.core.is_some())
            && !rr.contains("relationships/metadata/core-properties\"")
        {
            if let Some(i) = rr.rfind("</Relationships>") {
                rr.insert_str(i, concat!(
                    r#"<Relationship Id="rIdJOcore" "#,
                    r#"Type="http://schemas.openxmlformats.org/package/2006/"#,
                    r#"relationships/metadata/core-properties" "#,
                    r#"Target="docProps/core.xml"/>"#,
                ));
            }
        }
        rr
    }

    /// 文書の情報(docProps/core.xml)。原本の他の欄(日時など)は残し、
    /// こちらが持つ5つの欄だけ置き直す。空の欄は消す
    pub fn core(&self, kept: &mut Kept) -> String {
        let mut cx = kept.core.take().unwrap_or_else(|| concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
            "<cp:coreProperties ",
            "xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" ",
            "xmlns:dc=\"http://purl.org/dc/elements/1.1/\" ",
            "xmlns:dcterms=\"http://purl.org/dc/terms/\" ",
            "xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" ",
            "xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
            "</cp:coreProperties>",
        ).to_string());
        for (tag, val) in [
            ("dc:creator", &self.doc.props.creator),
            ("dc:title", &self.doc.props.title),
            ("cp:keywords", &self.doc.props.keywords),
            ("dc:subject", &self.doc.props.subject),
            ("dc:description", &self.doc.props.description),
        ] {
            // 既存の欄を外す(<tag>…</tag> と <tag/> の両方)
            let open = format!("<{tag}");
            while let Some(i) = cx.find(&open) {
                let close = format!("</{tag}>");
                if let Some(j) = cx[i..].find(&close) {
                    cx.replace_range(i..i + j + close.len(), "");
                } else if let Some(j) = cx[i..].find("/>") {
                    cx.replace_range(i..i + j + 2, "");
                } else {
                    break;
                }
            }
            if !val.is_empty() {
                if let Some(i) = cx.rfind("</cp:coreProperties>") {
                    cx.insert_str(i, &format!("<{tag}>{}</{tag}>", esc(val)));
                }
            }
        }
        cx
    }

    /// `word/styles.xml` of a document without styles of its own.
    /// このアプリで足したスタイルはその後ろに追記する
    pub fn styles(&self) -> String {
        let NewParts { doc, theme, orig_num, .. } = *self;
        // **新規の文書は同梱の既定のひな型を持ちます**(2026-08-26 発注者
        // 「初期設定ができていないのでは」)。前は最小の6スタイルだけで、
        // 既定の書体も大きさも styles.xml に入っていませんでした。それでは
        // 開く機械ごとに見た目が変わります
        let fallback;
        let t = match theme {
            Some(t) => t,
            None => {
                fallback = typeset::theme::default_theme();
                &fallback
            }
        };
        let mut s = styles_from_theme(t, &doc.lang_default);
        let add = super::super::write_styles::new_styles_xml(doc, &s, orig_num);
        if let Some(pnt) = s.rfind("</w:styles>") {
            s.insert_str(pnt, &add);
        }
        s
    }

    /// 本文の rels。原本の関係(既存の画像・ヘッダー等)は残し、
    /// 挿した画像のぶん(rIdJO1〜)と、新しく作るヘッダー・フッターを足す
    pub fn document_rels(&self, kept: &mut Kept) -> Option<String> {
        let NewParts { doc, media, hdr, ftr, new_hf, comments, notes, endnotes, lists, settings, body, .. } = *self;
        let needed = kept.rels.is_some() || !media.is_empty() || hdr.is_some() || ftr.is_some() || settings || !new_hf.is_empty() || !comments.is_empty() || !kept.has_styles || !collect_links(doc).is_empty() || (lists && !kept.has_num);
        if !needed {
            return None;
        }
        let mut rels = kept.rels.take().unwrap_or_else(|| {
            concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>"
            ).to_string()
        });
        // 今回作り直す番号(rIdJO1〜n)だけ除いておく。残すと Id が重なる。
        // それより先の rIdJO は開き直した既存画像の参照なので触らない
        for n in 1..=media.len() {
            let needle = format!("<Relationship Id=\"rIdJO{n}\"");
            if let Some(i) = rels.find(&needle) {
                if let Some(j) = rels[i..].find("/>") {
                    rels.replace_range(i..i + j + 2, "");
                }
            }
        }
        let mut add = String::new();
        for (i, m) in media.iter().enumerate() {
            let n = i + 1;
            let (ext, _) = image_kind(m);
            add.push_str(&format!(
                r#"<Relationship Id="rIdJO{n}" Type="{RNS_DOC}/image" Target="media/joimg{n}.{ext}"/>"#
            ));
        }
        // リンクの関係(外部の的)。**書いた r:id は必ず宣言する** —
        // 宣言の無い r:id は Word が「修復」に入る。前の保存が残した
        // 同じ Id は除いてから置き直す(番号は collect_links の並び)
        for i in 0..collect_links(doc).len() {
            let rid = link_rid(i);
            let needle = format!("<Relationship Id=\"{rid}\"");
            if let Some(at) = rels.find(&needle) {
                if let Some(j) = rels[at..].find("/>") {
                    rels.replace_range(at..at + j + 2, "");
                }
            }
        }
        for (i, url) in collect_links(doc).into_iter().enumerate() {
            add.push_str(&format!(
                r#"<Relationship Id="{}" Type="{RNS_DOC}/hyperlink" Target="{}" TargetMode="External"/>"#,
                link_rid(i),
                esc(&url),
            ));
        }
        // コメント(comments.xml)への関係。無いときだけ足す
        if !comments.is_empty() && !rels.contains("Target=\"comments.xml\"") {
            add.push_str(&format!(
                r#"<Relationship Id="rIdJOcm" Type="{RNS_DOC}/comments" Target="comments.xml"/>"#
            ));
        }
        // 注(footnotes.xml / endnotes.xml)への関係。無いときだけ足す
        for (need, id, kind, target) in [
            (notes, "rIdJOfn", "footnotes", "footnotes.xml"),
            (endnotes, "rIdJOen", "endnotes", "endnotes.xml"),
        ] {
            if need && !rels.contains(&format!("Target=\"{target}\"")) {
                add.push_str(&format!(
                    r#"<Relationship Id="{id}" Type="{RNS_DOC}/{kind}" Target="{target}"/>"#
                ));
            }
        }
        // **スタイルとテーマへの関係。** こちらが styles.xml を作ったときは
        // 対で theme1.xml も置くので、両方の関係が要ります。無いと Word が
        // テーマの書体を解けず、役ごとの分け(見出し=ゴシック/本文=明朝)が
        // 効きません
        if lists && !kept.has_num
            && !rels.contains("/numbering\"") && !add.contains("/numbering\"")
        {
            add.push_str(&format!(
                r#"<Relationship Id="rIdJOnum" Type="{RNS_DOC}/numbering" Target="numbering.xml"/>"#
            ));
        }
        if !kept.has_styles {
            for (rid, kind, target) in [
                ("rIdJOsty", "styles", "styles.xml"),
                ("rIdJOthm", "theme", "theme/theme1.xml"),
            ] {
                // 同じ種類の関係は1つだけです。すでに在れば足しません
                if !rels.contains(&format!("/{kind}\"")) && !add.contains(&format!("/{kind}\"")) {
                    add.push_str(&format!(
                        r#"<Relationship Id="{rid}" Type="{RNS_DOC}/{kind}" Target="{target}"/>"#
                    ));
                }
            }
        }
        if kept.add_fonts && !add.contains("/fontTable\"") {
            add.push_str(&format!(
                r#"<Relationship Id="rIdJOfnt" Type="{RNS_DOC}/fontTable" Target="fontTable.xml"/>"#
            ));
        }
        // 設定(settings.xml)への関係。素の文書に設定を足したときだけ要る
        // Checked by type, as the core properties above: `/word/settings.xml`
        // is the same part (Part 1 11.3.3, one relationship from the main
        // document)
        if settings
            && !rels.contains("relationships/settings\"")
        {
            add.push_str(&format!(
                r#"<Relationship Id="rIdJOset" Type="{RNS_DOC}/settings" Target="settings.xml"/>"#
            ));
        }
        // このアプリで作るヘッダー・フッター(johdr/joftr)の関係。
        // 原本由来の部品(header1.xml 等)は参照も rels も原本のまま
        for (rid, ty, part) in [
            hdr.as_ref().map(|(n, _)| ("rIdJOhdr", "header", n.as_str())),
            ftr.as_ref().map(|(n, _)| ("rIdJOftr", "footer", n.as_str())),
        ].into_iter().flatten() {
            let Some(target) = part.strip_prefix("word/") else { continue };
            if !target.starts_with("johdr") && !target.starts_with("joftr") {
                continue;
            }
            // 前の保存が残した同じ Id は除く(残すと Id が重なる)
            let needle = format!("<Relationship Id=\"{rid}\"");
            if let Some(i) = rels.find(&needle) {
                if let Some(j) = rels[i..].find("/>") {
                    rels.replace_range(i..i + j + 2, "");
                }
            }
            add.push_str(&format!(
                r#"<Relationship Id="{rid}" Type="{RNS_DOC}/{ty}" Target="{target}"/>"#
            ));
        }
        // The last section names the header or footer part the file already holds (the reader
        // gave it the part it inherited) and the part is not written again: the relationship the
        // name points to goes to that part
        for (rid, ty, kept) in [("rIdJOhdr", "header", &doc.header.part), ("rIdJOftr", "footer", &doc.footer.part)] {
            let has = |x: &str| x.contains(&format!("Id=\"{rid}\""));
            if body.contains(&format!("r:id=\"{rid}\"")) && !has(&rels) && !has(&add) {
                if let Some(t) = kept.as_deref().and_then(|p| p.strip_prefix("word/")) {
                    add.push_str(&format!(r#"<Relationship Id="{rid}" Type="{RNS_DOC}/{ty}" Target="{t}"/>"#));
                }
            }
        }
        for x in new_hf {
            let ty = if x.footer { "footer" } else { "header" };
            let needle = format!("<Relationship Id=\"{}\"", x.rid);
            if let Some(i) = rels.find(&needle) {
                if let Some(j) = rels[i..].find("/>") {
                    rels.replace_range(i..i + j + 2, "");
                }
            }
            add.push_str(&format!(
                r#"<Relationship Id="{}" Type="{RNS_DOC}/{ty}" Target="{}"/>"#,
                x.rid,
                x.name.strip_prefix("word/").unwrap_or(&x.name),
            ));
        }
        // **自己完結の `<Relationships/>` も受ける。** 閉じ札を探すだけだと、
        // 関係の1つも無い文書に足したぶんが**黙って落ちる**
        // (画像・コメント・設定も同じ道を通るので、そこも一緒に直る)
        if !add.is_empty() {
            match rels.rfind("</Relationships>") {
                Some(p) => rels.insert_str(p, &add),
                None => {
                    if let Some(p) = rels.rfind("/>") {
                        rels.replace_range(p..p + 2, &format!(">{add}</Relationships>"));
                    }
                }
            }
        }
        Some(rels)
    }

    /// 設定(settings.xml)。ページの色を見せる旗と、ハイフネーションの旗を
    /// 織り込む。原本の settings は他の設定ごと生かす(丸ごと作り直さない)
    pub fn settings_xml(&self, kept: &mut Kept) -> String {
        let mut st = kept.settings.take().unwrap_or_else(|| if self.is_new { NEW_SETTINGS } else { NO_SETTINGS }.to_string());
        if self.doc.page_color.is_some() && !st.contains("displayBackgroundShape") {
            super::super::write_settings::put_setting(&mut st, "displayBackgroundShape", "<w:displayBackgroundShape/>");
        }
        if self.doc.hyphenate {
            if !st.contains("<w:autoHyphenation") {
                super::super::write_settings::put_setting(&mut st, "autoHyphenation", "<w:autoHyphenation/>");
            }
        } else if let Some(i) = st.find("<w:autoHyphenation") {
            if let Some(j) = st[i..].find("/>") {
                st.replace_range(i..i + j + 2, "");
            }
        }
        if self.even_odd {
            st = super::super::write_hf::settings_with_even_odd(&st);
        }
        st = super::super::write_settings::with_model(&st, self.doc);
        st
    }
}
