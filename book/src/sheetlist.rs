//! The list of sheets of a workbook: the lasting number of a sheet, taking a sheet out, and
//! making a copy of one.

use crate::refs::{rename_table_refs_in, quote_sheet};
use crate::{Book, Sheet};

/// Gives a number to every place of `ids` that has none, or that has the number of an earlier
/// place (a copy). A new number is higher than all of them and than `last`. Returns the highest.
pub fn fill_sheet_ids(ids: &mut [Option<u32>], last: u32) -> u32 {
    let mut last = ids.iter().flatten().copied().fold(last, u32::max);
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if id.is_none_or(|n| !seen.insert(n)) {
            last += 1;
            *id = Some(last);
            seen.insert(last);
        }
    }
    last
}

/// Outside string literals, puts `#REF!` where the formula reads the sheet `sheet`
/// (`売上!A1`, `'売上'!$A$1:$B$2`, `売上!A:B`) or one of the tables `tables` (`表1[金額]`).
/// Returns the new formula when it changed.
pub fn drop_refs_in(f: &str, sheet: &str, tables: &[&str]) -> Option<String> {
    let cs: Vec<char> = f.chars().collect();
    let low = |s: &[char]| s.iter().collect::<String>().to_lowercase();
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let heads: Vec<Vec<char>> = [format!("{sheet}!"), format!("'{}'!", sheet.replace('\'', "''")), quote_sheet(sheet) + "!"]
        .iter()
        .map(|h| h.chars().collect())
        .collect();
    let mut out = String::new();
    let (mut i, mut changed, mut in_str) = (0, false, false);
    'next: while i < cs.len() {
        let c = cs[i];
        if c == '"' {
            in_str = !in_str;
        }
        let starts = !in_str && !(i > 0 && (word(cs[i - 1]) || cs[i - 1] == '\''));
        if starts {
            for h in &heads {
                if cs.len() < i + h.len() || low(&cs[i..i + h.len()]) != low(h) {
                    continue;
                }
                let mut j = i + h.len();
                if cs[j..].starts_with(&['#', 'R', 'E', 'F', '!']) {
                    j += 5;
                }
                while j < cs.len() && (word(cs[j]) || cs[j] == '$') {
                    j += 1;
                }
                // The second corner of a range
                if cs.get(j) == Some(&':') && cs.get(j + 1).is_some_and(|c| word(*c) || *c == '$') {
                    j += 1;
                    while j < cs.len() && (word(cs[j]) || cs[j] == '$') {
                        j += 1;
                    }
                }
                out.push_str("#REF!");
                (i, changed) = (j, true);
                continue 'next;
            }
            for t in tables {
                let h: Vec<char> = t.chars().chain(['[']).collect();
                if t.is_empty() || cs.len() < i + h.len() || low(&cs[i..i + h.len()]) != low(&h) {
                    continue;
                }
                let (mut j, mut depth) = (i + h.len(), 1);
                while j < cs.len() && depth > 0 {
                    match cs[j] {
                        '\'' => j += 1, // the escape of a structured reference
                        '[' => depth += 1,
                        ']' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                out.push_str("#REF!");
                (i, changed) = (j.min(cs.len()), true);
                continue 'next;
            }
        }
        out.push(c);
        i += 1;
    }
    changed.then_some(out)
}

/// The formula inside a defined name kept as the text of the file
/// (`<definedName …>formula</definedName>`), rewritten by `f`
pub(crate) fn rewrite_raw_name(raw: &mut String, f: impl Fn(&str) -> Option<String>) {
    let (Some(a), Some(b)) = (raw.find('>'), raw.rfind("</")) else { return };
    if a + 1 > b {
        return;
    }
    let text = raw[a + 1..b]
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    if let Some(t) = f(&text) {
        let t = t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        raw.replace_range(a + 1..b, &t);
    }
}

impl Book {
    /// A new, empty sheet for this workbook. Its default row height and column width are those
    /// of the workbook (the first sheet's: a file states them on every sheet, and Excel gives a
    /// new sheet the same ones), not the built-in ones: rows of an opened file are 20 px high
    /// and a new sheet's must not be 25.
    pub fn fresh_sheet(&self, name: &str) -> Sheet {
        let mut s = Sheet::new(name);
        if let Some(t) = self.sheets.first() {
            s.default_row_height = t.default_row_height;
            s.default_row_auto = t.default_row_auto;
            s.base_fmt = t.base_fmt.clone();
            s.default_col_mm = t.default_col_mm;
            s.default_col_xlsx = t.default_col_xlsx;
            s.base_col_xlsx = t.base_col_xlsx;
        }
        s
    }

    /// Gives every sheet a lasting number ([`Sheet::file_id`]) that was never used in this
    /// workbook. To be called before a save: the file and the workbook in memory then agree, and
    /// the next save finds the parts of each sheet.
    pub fn number_sheets(&mut self) {
        let mut ids: Vec<Option<u32>> = self.sheets.iter().map(|s| s.file_id).collect();
        let last = self.file_sheets.iter().copied().fold(self.last_file_id, u32::max);
        self.last_file_id = fill_sheet_ids(&mut ids, last);
        for (s, id) in self.sheets.iter_mut().zip(ids) {
            s.file_id = id;
        }
    }

    /// Takes the sheet `at` out of the workbook. What reads it (formulas, defined names) reads
    /// `#REF!` afterwards, as in Excel: a file with a formula that names a sheet it does not
    /// have is refused there.
    pub fn remove_sheet(&mut self, at: usize) -> Sheet {
        let gone = self.sheets.remove(at);
        let tables: Vec<&str> = gone.tables.iter().map(|t| t.name.as_str()).chain(gone.data.is_some().then_some(gone.name.as_str())).collect();
        let drop = |f: &str| drop_refs_in(f, &gone.name, &tables);
        for s in &mut self.sheets {
            crate::lineedit::rewrite_sheet_formulas(s, &drop);
        }
        for raw in &mut self.names_raw {
            rewrite_raw_name(raw, drop);
        }
        // The pivot tables on the sheet go with it. One that only reads the sheet stays with
        // its cache, and says so when it is refreshed
        self.pivots.retain(|d| d.sheet != gone.name);
        self.carried_pivots.retain(|c| c.sheet != gone.name);
        gone
    }

    /// The pivot tables of the sheet `from` for its copy `to`. A copy reads the same source as
    /// the original and shares its cache, as in Euro-Office
    pub fn copy_pivots(&mut self, from: &str, to: &str) {
        let copies: Vec<crate::PivotDef> = self
            .pivots
            .iter()
            .filter(|d| d.sheet == from)
            .map(|d| {
                let mut c = d.clone();
                c.source = d.source_sheet().to_string();
                c.sheet = to.to_string();
                c
            })
            .collect();
        self.pivots.extend(copies);
        let carried: Vec<crate::pivot::CarriedPivot> = self
            .carried_pivots
            .iter()
            .filter(|c| c.sheet == from)
            .map(|c| crate::pivot::CarriedPivot { sheet: to.to_string(), ..c.clone() })
            .collect();
        self.carried_pivots.extend(carried);
    }

    /// A copy of the sheet `at` under the name `name`, not yet in the workbook. The pictures and
    /// shapes that came from the file are new ones on the copy (a save writes them), the tables
    /// get names of their own, and the defined names belong to the copy only.
    pub fn copy_of_sheet(&self, at: usize, name: &str) -> Sheet {
        let mut copy = self.sheets[at].clone();
        copy.rename(name);
        copy.file_id = None;
        copy.view_extra.retain(|(k, _)| k != "tabSelected");
        let read = std::mem::take(&mut copy.images);
        copy.images_new.splice(0..0, read);
        // The charts of the copy are charts of its own, and those that read the sheet read the copy
        let (charts, read): (Vec<_>, Vec<_>) = std::mem::take(&mut copy.shapes).into_iter().partition(|s| s.read_chart != 0);
        copy.shapes = charts;
        copy.shapes_new.splice(0..0, read);
        let old = &self.sheets[at].name;
        for c in &mut copy.read_charts {
            c.z = crate::DETACHED_Z;
            c.shown = 0;
            if let Some(x) = crate::lineedit::map_chart_refs(&c.xml, &mut |f| crate::rename_refs_in(f, old, name)) {
                c.xml = x;
            }
        }
        for d in &mut copy.names {
            d.scoped = true;
        }
        let mut used: Vec<String> = self.sheets.iter().flat_map(|s| &s.tables).map(|t| t.name.to_lowercase()).collect();
        // The table of a large-table sheet is named after its sheet (`rename` above)
        let own = if copy.data.is_some() { 0 } else { copy.tables.len() };
        for i in 0..own {
            let old = copy.tables[i].name.clone();
            let new = (1..).map(|n| format!("{old}_{n}")).find(|n| !used.contains(&n.to_lowercase())).unwrap_or_default();
            used.push(new.to_lowercase());
            for c in copy.cells.values_mut() {
                if let Some(nf) = c.formula.as_deref().and_then(|f| rename_table_refs_in(f, &old, &new)) {
                    c.formula = Some(nf);
                }
            }
            copy.tables[i].name = new;
        }
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_to_a_removed_sheet_become_ref_errors() {
        let d = |f: &str| drop_refs_in(f, "売 上", &["表1"]).unwrap_or_else(|| f.to_string());
        assert_eq!(d("'売 上'!A1+1"), "#REF!+1");
        assert_eq!(d("SUM('売 上'!$A$1:$B$2,B1)"), "SUM(#REF!,B1)");
        assert_eq!(d("SUM(表1[金額])+大表1[金額]"), "SUM(#REF!)+大表1[金額]");
        assert_eq!(d("COUNTA(表1[[#All],[金額]])"), "COUNTA(#REF!)");
        assert_eq!(d("\"'売 上'!A1\"&C1"), "\"'売 上'!A1\"&C1");
        assert_eq!(drop_refs_in("SUM(One!A:B)-Done!A1", "one", &[]).unwrap(), "SUM(#REF!)-Done!A1");
    }

    #[test]
    fn a_number_is_used_once() {
        let mut ids = [Some(3), None, Some(3), Some(1)];
        assert_eq!(fill_sheet_ids(&mut ids, 7), 9);
        assert_eq!(ids, [Some(3), Some(8), Some(9), Some(1)]);
    }
}
