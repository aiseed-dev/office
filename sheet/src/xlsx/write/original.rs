//! What a save takes from the original file: the parts carried over as they were, and the ones
//! that are written again on the base of the original

use super::*;

pub(super) struct Original {
    /// The parts that go into the new file: name and bytes
    pub carried: Vec<(String, Vec<u8>)>,
    /// How the sheets go with those of the original
    pub plan: SheetPlan,
    /// Chart sheets are carried over only when there is an original file to carry them from
    pub chart_kept: Vec<bool>,
    /// The parts of the original that only its removed sheets use
    pub left_over: std::collections::HashSet<String>,
    /// The print settings and the drawing reference of each sheet, as written there
    pub sheet_extras: Vec<String>,
    /// The legacy drawing of each sheet (form controls, embedded objects) and the VML parts
    pub sheet_legacy: Vec<LegacyCarry>,
    pub vml: std::collections::HashMap<String, Vec<u8>>,
    /// `[Content_Types].xml` and the relationships of the sheets are not carried as they are:
    /// they are made again with those of the links and the comments
    pub ct: Option<String>,
    pub sheet_rels: Vec<Option<String>>,
    /// The relationships of the sheets of the original that are not in the workbook any more
    gone_rels: Vec<String>,
    /// The pivot parts of the original that the model holds are written again from the model
    pub pivot_claimed: super::super::pivot::Claimed,
    pub styles: Option<String>,
    /// The workbook's own theme part: its format scheme (fills, lines, effects) and object
    /// defaults are kept, while the colours are the model's
    pub theme: Option<String>,
    /// The shared strings of the original, which hold the formats inside the cells
    pub shared: Option<String>,
    /// The formats written directly in the sheets (as openpyxl does): the text without formats
    /// to its `<r>` elements
    pub inline: std::collections::HashMap<String, String>,
    /// The `r:id`s of the sheets of the original, and their parts in the same order
    rids: Vec<Option<String>>,
    parts: Vec<String>,
}

impl Original {
    /// Without an original (or with one that is no zip file) nothing is carried
    pub fn read<R: Read + Seek>(book: &Book, original: Option<R>) -> Self {
        let mut o = Original {
            carried: Vec::new(),
            plan: SheetPlan::new(book, "", ""),
            chart_kept: vec![false; book.sheets.len()],
            left_over: Default::default(),
            sheet_extras: Vec::new(),
            sheet_legacy: Vec::new(),
            vml: Default::default(),
            ct: None,
            sheet_rels: Vec::new(),
            gone_rels: Vec::new(),
            pivot_claimed: Default::default(),
            styles: None,
            theme: None,
            shared: None,
            inline: Default::default(),
            rids: Vec::new(),
            parts: Vec::new(),
        };
        let Some(Ok(mut z)) = original.map(zip::ZipArchive::new) else { return o };
        // **どの部品がどのシートの物かは r:id で解く**(読みと同じ道理)。
        // 部品の番号は `<sheet>` の並びとは一致しない。ここを部品の番号で
        // 数えていたので、引き継ぐ印刷設定と図形が別のシートへ付いていた
        let mut orig_wb = String::new();
        if let Ok(mut f) = z.by_name("xl/workbook.xml") {
            let _ = f.read_to_string(&mut orig_wb);
        }
        let mut orig_wb_rels = String::new();
        if let Ok(mut f) = z.by_name("xl/_rels/workbook.xml.rels") {
            let _ = f.read_to_string(&mut orig_wb_rels);
        }
        o.rids = sheet_rids(&orig_wb);
        o.plan = SheetPlan::new(book, &orig_wb, &orig_wb_rels);
        for (i, sh) in book.sheets.iter().enumerate() {
            o.chart_kept[i] = sh.chartsheet && o.plan.from[i].is_some();
        }
        o.parts = {
            let entries: Vec<String> = (0..z.len())
                .filter_map(|i| z.by_index(i).ok().map(|f| f.name().to_string()))
                .collect();
            let mut parts: Vec<String> = entries
                .iter()
                .filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
                .cloned()
                .collect();
            parts.sort_by(|a, b| {
                sheet_part_no(a).cmp(&sheet_part_no(b)).then_with(|| a.cmp(b))
            });
            let rels: Vec<(String, String)> = parse_rels(&orig_wb_rels)
                .into_iter()
                .filter(|(id, _, _, ext)| !id.is_empty() && !ext)
                .map(|(id, _, target, _)| (id, resolve_book_target(&target)))
                .collect();
            sheet_parts(&o.rids, &rels, &entries, &parts)
        };
        for i in 0..z.len() {
            let Ok(mut f) = z.by_index(i) else { continue };
            let name = f.name().to_string();
            let mut buf = Vec::new();
            if f.read_to_end(&mut buf).is_err() {
                continue;
            }
            o.part(book, name, buf);
        }
        o.without_gone_sheets();
        o
    }

    /// The place in the workbook of the sheet a part of the original belongs to
    fn now_at(&self, part: &str) -> Option<usize> {
        self.parts.iter().position(|p| p == part).and_then(|k| self.plan.now_at(k))
    }

    /// One part of the original
    fn part(&mut self, book: &Book, name: String, buf: Vec<u8>) {
        let regenerated = name.starts_with("xl/worksheets/sheet")
            && name.ends_with(".xml")
            || name == "xl/sharedStrings.xml"
            || name == "xl/styles.xml"
            || name == "xl/calcChain.xml"
            // コメントの部品はこちらが作り直す
            || name.starts_with("xl/comments")
            // スレッドと人の一覧もモデルが正。**古い物を残すと
            // 新しい写しと食い違う**(この節が直したかった穴そのもの)
            || name.starts_with("xl/threadedComments/")
            || name.starts_with("xl/persons/")
            || name.starts_with("xl/drawings/vmlDrawing");
        if name.starts_with("xl/drawings/vmlDrawing") {
            self.vml.insert(name.clone(), buf.clone());
        }
        // The relationships of a VML drawing (its pictures, the objects it holds) go with
        // the drawing under its new name
        if name.starts_with("xl/drawings/_rels/vmlDrawing") {
            self.vml.insert(name.clone(), buf.clone());
            return;
        }
        if name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml") {
            // シート本体は作り直すが、印刷まわりと図形の参照は引き継ぐ
            let s = String::from_utf8_lossy(&buf);
            // セルの中に直に書かれた飾りを拾う(openpyxl の書き方)
            self.inline.extend(crate::xlsx::read::rich_inline(&s));
            let mut extra = String::new();
            for pat in ["<printOptions", "<pageMargins", "<pageSetup", "<drawing"] {
                if let Some(i) = s.find(pat) {
                    if let Some(j) = s[i..].find("/>") {
                        extra.push_str(&s[i..i + j + 2]);
                    }
                }
            }
            // 部品の番号ではなく**このシートの並び順**へ入れる
            if let Some(k) = self.now_at(&name) {
                while self.sheet_extras.len() <= k {
                    self.sheet_extras.push(String::new());
                }
                self.sheet_extras[k] = extra;
                while self.sheet_legacy.len() <= k {
                    self.sheet_legacy.push(LegacyCarry::default());
                }
                self.sheet_legacy[k] = legacy_carry(&s);
            }
        }
        if name == "xl/workbook.xml" {
            let patched = self.workbook(book, &String::from_utf8_lossy(&buf));
            self.carried.push((name, patched.into_bytes()));
            return;
        }
        // The workbook's theme, whatever its name (Excel's gallery
        // templates keep `theme11.xml`): the model's colours are
        // written as `theme1.xml` below, so the original is not
        // self.carried. A chart's `themeOverrideN.xml` is kept
        if is_book_theme(&name) {
            if self.theme.is_none() {
                self.theme = Some(String::from_utf8_lossy(&buf).to_string());
            }
            return;
        }
        if name == "xl/sharedStrings.xml" {
            // 原本の共有文字列は**セルの中の飾りの土台**として持つ。
            // 作り直すと、字は残るが色や太さが消えます
            // (2026-08-28、台帳の第4便)
            self.shared = Some(String::from_utf8_lossy(&buf).to_string());
            return;
        }
        if name == "xl/styles.xml" {
            // 原本の書式表は**据え置き合成の土台**として持つ
            // (作り直すと、読みで拾えない書式が消える — 発注者 2026-08-06)
            // A styles.xml that is not well-formed XML (an older version of this
            // app wrote one without the space between attributes) is not self.carried:
            // the styles are built again from the cells, so the saved file is valid
            if well_formed(&buf) {
                self.styles = Some(String::from_utf8_lossy(&buf).to_string());
            }
            return;
        }
        if name.starts_with("xl/tables/") {
            return; // 表オブジェクトはモデルから作り直す
        }
        if name == "docProps/core.xml" {
            // ブックの情報はこちらのモデルが正。原文の他の欄は残す
            let s = String::from_utf8_lossy(&buf).to_string();
            self.carried.push((name, patch_core_props(&s, &book.props).into_bytes()));
            return;
        }
        if name == "docProps/custom.xml" {
            return; // カスタムプロパティはモデルから作り直す(下)
        }
        if name == "[Content_Types].xml" {
            self.ct = Some(String::from_utf8_lossy(&buf).to_string());
            return;
        }
        if let Some(base) = name
            .strip_prefix("xl/worksheets/_rels/")
            .and_then(|r| r.strip_suffix(".rels"))
        {
            // この rels の持ち主の部品を、並び順へ直して置く
            if let Some(k) = self.now_at(&format!("xl/worksheets/{base}")) {
                while self.sheet_rels.len() <= k {
                    self.sheet_rels.push(None);
                }
                self.sheet_rels[k] = Some(String::from_utf8_lossy(&buf).to_string());
            } else {
                self.gone_rels.push(String::from_utf8_lossy(&buf).to_string());
            }
            return;
        }
        if name == "xl/_rels/workbook.xml.rels" {
            // 本体は並び順の番号で書き出すので、的もそこへ向け直す
            let s = String::from_utf8_lossy(&buf).to_string();
            let fixed = patch_book_rels(&s, &self.rids, &self.plan, has_persons(book), &self.chart_kept);
            self.carried.push((name, fixed.into_bytes()));
            return;
        }
        // A VBA project is never run. It is self.carried over byte for byte into a
        // macro-enabled file (.xlsm, .xltm) and not written into any other (the macro-enabled content type goes below)
        if (is_vba_part(&name) || name.to_ascii_lowercase().starts_with("xl/_rels/vbaproject")) && !book::macros::keep_vba() {
            return;
        }
        if name == "docProps/app.xml" && self.plan.changed {
            self.carried.push((name, drop_part_titles(&String::from_utf8_lossy(&buf)).into_bytes()));
            return;
        }
        if !regenerated {
            self.carried.push((name, buf));
        }
    }

    /// `xl/workbook.xml` of the original with what the model says of the workbook
    fn workbook(&self, book: &Book, s: &str) -> String {
        // 名前の定義はこちらの帳簿(モデル+原文持ち越し)が正。
        // 原本の definedNames を置き換えて持ち越す
        let patched = patch_defined_names(s, &defined_names_xml(book));
        // The sheets are the model's: their names, order and state
        let patched = self.plan.patch_workbook(&patched, book);
        // 計算方法もこちらが正(F9 で手動にしたら残す)
        let patched = patch_calc_pr(&patched, book.calc_manual);
        // 読み取り専用のお願い(鍵ではない)
        let patched = patch_protection(&patched, book.read_only_rec, book.lock_structure, book.lock_key.as_ref());
        // 反復計算も原本の calcPr に織り込む(無ければ足し、切っていれば外す)
        if let Some(start) = patched.find("<calcPr") {
            match patched[start..].find('>') {
                Some(len) => {
                    let tag = &patched[start..start + len + 1];
                    format!(
                        "{}{}{}",
                        &patched[..start],
                        patch_refmode(&patch_iterate(tag, book.calc_iter), book.r1c1),
                        &patched[start + len + 1..]
                    )
                }
                None => patched,
            }
        } else if book.calc_iter.is_some() || book.r1c1 {
            // calcPr が無い原本に反復だけ足す(manual と同じ差し込み場所)
            let ins = calc_pr_xml(book);
            if let Some(p) = patched.find("</definedNames>") {
                let at = p + "</definedNames>".len();
                format!("{}{}{}", &patched[..at], ins, &patched[at..])
            } else if let Some(p) = patched.find("</sheets>") {
                let at = p + "</sheets>".len();
                format!("{}{}{}", &patched[..at], ins, &patched[at..])
            } else {
                patched
            }
        } else {
            patched
        }
    }

    /// Takes out the parts that only removed sheets use, and finds the pivot parts that the model
    /// holds
    fn without_gone_sheets(&mut self) {
        // Before the parts of the removed sheets are taken out, while their pivot
        // tables still say which caches they use
        let of_sheets: Vec<&String> = self.sheet_rels.iter().flatten().chain(self.gone_rels.iter()).collect();
        self.pivot_claimed = super::super::pivot::claimed(&of_sheets, &self.carried);
        let gone_sheets: Vec<String> = (0..self.parts.len()).filter(|k| self.plan.now_at(*k).is_none()).map(|k| self.parts[k].clone()).collect();
        if !gone_sheets.is_empty() {
            let targets = |rels: &str| -> Vec<String> {
                parse_rels(rels).into_iter().filter(|r| !r.3).map(|r| part_target("xl/worksheets", &r.2)).collect()
            };
            let mut gone: Vec<String> = self.gone_rels.iter().flat_map(|r| targets(r)).collect();
            gone.extend(gone_sheets.into_iter().filter(|p| !p.starts_with("xl/worksheets/")));
            let mut kept: Vec<String> = self.sheet_rels.iter().flatten().flat_map(|r| targets(r)).collect();
            for (owner, dir) in [("_rels/.rels", ""), ("xl/_rels/workbook.xml.rels", "xl")] {
                if let Some((_, buf)) = self.carried.iter().find(|(n, _)| n == owner) {
                    let rels = parse_rels(&String::from_utf8_lossy(buf));
                    kept.extend(rels.into_iter().filter(|r| !r.3).map(|r| part_target(dir, &r.2)));
                }
            }
            self.left_over = parts_left_over(&self.carried, gone, kept);
            self.carried.retain(|(n, _)| !self.left_over.contains(n));
        }
    }
}
