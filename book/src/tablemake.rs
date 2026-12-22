//! What Euro-Office decides when a range becomes a table (Format as Table, Insert > Table):
//! the names of the columns and whether the first row is taken as the headings
//! (`autofilters.js`: `_generateColumnNameWithoutTitle`, `_isAddNameColumn`,
//! `isRangeIntersectionTableOrFilter`). The table part is ECMA-376 18.5.1.2 (`table`) with
//! its `tableColumns` (18.5.1.3), whose names must be the text of the heading cells and unique.

use super::types::*;

/// The names of the columns from the text of the heading cells. An empty cell gets the word
/// and the next number (`Column1`, `Column2`, the number counts the empty cells), a name that
/// is taken (case does not matter) gets the number that follows the count so far
/// (`Name`, `Name2`), and a number that is the text of another heading is skipped.
pub fn column_names(headings: &[String], word: &str) -> Vec<String> {
    let taken_in_row: std::collections::HashSet<String> = headings.iter().map(|h| h.to_lowercase()).collect();
    let mut unique: std::collections::HashSet<String> = Default::default();
    let mut index = 1u32;
    let mut out = Vec::with_capacity(headings.len());
    for h in headings {
        let (template, mut val) = if h.is_empty() {
            let v = format!("{word}{index}");
            index += 1;
            (word.to_string(), v)
        } else {
            (h.clone(), h.clone())
        };
        let mut duplicate = false;
        loop {
            if duplicate {
                index += 1;
                val = format!("{template}{index}");
            }
            let low = val.to_lowercase();
            if unique.contains(&low) {
                duplicate = true;
                continue;
            }
            if duplicate && taken_in_row.contains(&low) {
                continue;
            }
            unique.insert(low);
            out.push(val);
            break;
        }
    }
    out
}

impl Sheet {
    /// Whether the first row of `a..=b` is taken as the headings by default (the Title check box
    /// of Euro-Office's Create Table window): the range has more than one row, and in one of
    /// the columns whose first cell is filled one of the first three cells holds text
    pub fn first_row_is_title(&self, a: Pos, b: Pos) -> bool {
        if a.row == b.row {
            return false;
        }
        for c in a.col..=b.col {
            let filled = self.get(Pos::new(a.row, c)).is_some_and(|x| !x.value.is_empty());
            if !filled {
                continue;
            }
            for r in a.row..=a.row + 2 {
                if matches!(self.get(Pos::new(r, c)).map(|x| &x.value), Some(Value::Text(_))) {
                    return true;
                }
            }
        }
        false
    }

    /// Whether `a..=b` meets a table, or an auto filter range (`filter`) that it does not
    /// cover from the same first row: a table cannot be made there (an auto filter that the new
    /// table covers from its first row turns into the table)
    pub fn table_range_conflict(&self, a: Pos, b: Pos, filter: Option<(Pos, Pos)>) -> bool {
        let meets = |p: Pos, q: Pos| p.row <= b.row && q.row >= a.row && p.col <= b.col && q.col >= a.col;
        if self.tables.iter().any(|t| meets(t.a, t.b)) {
            return true;
        }
        match filter {
            Some((f0, f1)) => {
                let covers = a.row <= f0.row && a.col <= f0.col && b.row >= f1.row && b.col >= f1.col && a.row == f0.row;
                meets(f0, f1) && !covers
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn empty_headings_are_numbered_and_repeated_ones_follow_the_count() {
        assert_eq!(column_names(&s(&["a", "b"]), "Column"), s(&["a", "b"]));
        assert_eq!(column_names(&s(&["", "x", ""]), "Column"), s(&["Column1", "x", "Column2"]));
        // A repeat takes the number after the empty ones counted so far
        assert_eq!(column_names(&s(&["Name", "Name", "Name"]), "Column"), s(&["Name", "Name2", "Name3"]));
        // The text of another heading is not given twice (Name2 is there already)
        assert_eq!(column_names(&s(&["Name", "Name", "Name2"]), "Column"), s(&["Name", "Name3", "Name2"]));
        // Case does not matter
        assert_eq!(column_names(&s(&["A", "a"]), "Column"), s(&["A", "a2"]));
        // An empty heading whose generated name is taken goes on counting (as Euro-Office does)
        assert_eq!(column_names(&s(&["Column1", ""]), "Column"), s(&["Column1", "Column3"]));
    }

    #[test]
    fn a_range_that_meets_a_table_is_refused_and_a_covered_filter_is_taken_over() {
        let mut sh = Sheet::new("S");
        sh.tables.push(TableDef { a: Pos::new(0, 0), b: Pos::new(3, 2), ..Default::default() });
        assert!(sh.table_range_conflict(Pos::new(2, 2), Pos::new(6, 4), None));
        assert!(!sh.table_range_conflict(Pos::new(5, 0), Pos::new(8, 2), None));
        let f = (Pos::new(10, 0), Pos::new(14, 2));
        assert!(!sh.table_range_conflict(Pos::new(10, 0), Pos::new(14, 2), Some(f)));
        assert!(!sh.table_range_conflict(Pos::new(10, 0), Pos::new(20, 4), Some(f)));
        // Starts below the first row of the filter: partly over it
        assert!(sh.table_range_conflict(Pos::new(12, 0), Pos::new(14, 2), Some(f)));
    }
}
