//! The parts of a docx, found by the relationships of the document

use super::*;

/// The package, with the relationships of the document (`word/_rels/document.xml.rels`)
pub(super) struct Package<R> {
    pub zip: zip::ZipArchive<R>,
    rels: String,
    /// The target of each relationship id: the pictures, the headers and the footers
    pub targets: std::collections::BTreeMap<String, String>,
}

impl<R: Read + Seek> Package<R> {
    pub fn open(src: R) -> Result<Self, String> {
        let mut zip = zip::ZipArchive::new(src).map_err(|e| format!("zipを開けません: {e}"))?;
        // A file that expands past the limit is refused before any part is read
        crate::zipguard::zip_guard(&mut zip)?;
        Ok(Package { zip, rels: String::new(), targets: Default::default() })
    }

    /// The text of a part; empty when there is none
    pub fn read(&mut self, path: &str) -> String {
        let mut t = String::new();
        if let Ok(mut f) = self.zip.by_name(path) {
            let _ = f.read_to_string(&mut t);
        }
        t
    }

    /// The text of the part of a kind (see [`Package::part`])
    pub fn text(&mut self, kind: &str, rule: &str) -> String {
        let path = self.part(kind, rule);
        self.read(&path)
    }

    /// 関係ID → 部品名 を先に引いておく。
    /// rels: <Relationship Id="rId5" Target="media/image1.png"/>。
    /// 画像の実体のほか、ヘッダー・フッターの部品名もここから引く
    pub fn relations(&mut self) {
        self.rels = self.read("word/_rels/document.xml.rels");
        // **属性の並び順を当てにしません**(2026-08-31 発注者)。前は `Id="` を
        // 見つけてから**その後ろ**で `Target="` を探していました。内閣府の様式
        // (document_4.docx)は `Type` `Target` `Id` の順に書いてあるので、次の
        // 関係の `Target` を拾って対応がずれ、**絵が3枚とも消えていました**。
        // すぐ下の `part` は最初から要素ごとに区切って読んでいます
        for r in self.rels.split("<Relationship").skip(1) {
            // 1つの要素の中だけを見ます
            let r = &r[..r.find('>').unwrap_or(r.len())];
            let draw = |k: &str| -> Option<String> {
                let i = r.find(k)? + k.len();
                let e = r[i..].find('"')? + i;
                Some(r[i..e].to_string())
            };
            if let (Some(id), Some(t)) = (draw("Id=\""), draw("Target=\"")) {
                self.targets.insert(id, unesc(&t));
            }
        }
    }

    /// **部品の在り処は関係で引きます。** `word/styles.xml` は慣習で、
    /// 決まりではありません。内閣府の様式(document_4.docx)は
    /// `word/styles2.xml` `word/settings2.xml` `word/theme/theme11.xml` を
    /// 使っていて、名前で探していたスタイル・設定・テーマが**1つも
    /// 読めていません**でした(2026-08-30)
    pub fn part(&self, kind: &str, rule: &str) -> String {
        let closing_kind = format!("/{kind}\"");
        for r in self.rels.split("<Relationship").skip(1) {
            let Some(ti) = r.find("Type=\"") else { continue };
            let Some(te) = r[ti + 6..].find('"') else { continue };
            if !r[ti + 6..ti + 6 + te].ends_with(&closing_kind[1..closing_kind.len() - 1]) {
                continue;
            }
            let Some(gi) = r.find("Target=\"") else { continue };
            let Some(ge) = r[gi + 8..].find('"') else { continue };
            let t = &r[gi + 8..gi + 8 + ge];
            // `/word/styles.xml` のような絶対の書き方も来ます
            return if let Some(x) = t.strip_prefix('/') {
                x.to_string()
            } else {
                format!("word/{t}")
            };
        }
        rule.to_string()
    }

    /// The pictures by the ids of their relationships, and the drawings of the SmartArt
    pub fn media(&mut self) -> Media {
        let mut media: std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>> =
            Default::default();
        for (id, target) in &self.targets {
            // Word's own templates write the target as "/word/media/image1.jpeg"
            // (absolute); documents saved by Word write "media/image1.jpeg"
            // (relative to word/). Both name the same part (2026-09-19)
            let rel = target.trim_start_matches('/');
            let rel = rel.strip_prefix("word/").unwrap_or(rel);
            if rel.starts_with("media/") {
                let path = format!("word/{rel}");
                if let Ok(mut mf) = self.zip.by_name(&path) {
                    let mut buf = Vec::new();
                    if mf.read_to_end(&mut buf).is_ok() {
                        media.insert(id.clone(), std::sync::Arc::new(buf));
                    }
                }
            }
        }
        self.diagrams(&mut media);
        media
    }

    /// The drawing part of each SmartArt Word laid out ([MS-ODRAWXML] 2.1.3): the data part's
    /// `dsp:dataModelExt relId` names it among the document's relationships. It is kept in
    /// `media` under the id of the data part (`r:dm`), which no picture uses
    fn diagrams(&mut self, media: &mut Media) {
        for r in self.rels.split("<Relationship").skip(1) {
            let r = &r[..r.find('>').unwrap_or(r.len())];
            let (Some(id), Some(ty), Some(t)) = (attr_str_opt(r, "Id"), attr_str_opt(r, "Type"), attr_str_opt(r, "Target")) else { continue };
            if !ty.ends_with("/diagramData") {
                continue;
            }
            let path = |t: &str| match t.strip_prefix('/') {
                Some(x) => x.to_string(),
                None => format!("word/{t}"),
            };
            let mut data = String::new();
            if self.zip.by_name(&path(&t)).ok().and_then(|mut f| f.read_to_string(&mut data).ok()).is_none() {
                continue;
            }
            let Some(i) = data.find("<dsp:dataModelExt") else { continue };
            let head = &data[i..data[i..].find('>').map_or(data.len(), |e| i + e)];
            let Some(drel) = attr_str_opt(head, "relId") else { continue };
            let Some(target) = self.targets.get(&drel) else { continue };
            let mut buf = Vec::new();
            if self.zip.by_name(&path(target)).ok().and_then(|mut f| f.read_to_end(&mut buf).ok()).is_some() {
                media.insert(id, std::sync::Arc::new(buf));
            }
        }
    }
}
