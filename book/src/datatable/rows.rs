//! Sorting the rows of a large table, and what its filter needs, worked out with polars.
//!
//! The order of a sort, the distinct values of a column with their counts, and the mask of the
//! rows whose value is one of a set are all computed by polars. The app decides which
//! distinct values stay (it applies its filter rules once for each distinct value, never once
//! for each row); this file turns that answer into a mask of rows.
//!
//! Without the `polars` feature every function here refuses with a message.

#[cfg(not(feature = "polars"))]
use super::DataTable;
#[cfg(not(feature = "polars"))]
use crate::Value;

#[cfg(feature = "polars")]
mod imp {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    use polars::prelude::*;

    use super::super::{DataTable, Store};
    use crate::Value;

    fn first_line(e: &PolarsError) -> String {
        e.to_string().lines().next().unwrap_or_default().trim().to_string()
    }

    /// Runs a polars computation; a panic inside polars becomes an error message.
    fn guarded<R>(f: impl FnOnce() -> Result<R, String>) -> Result<R, String> {
        match catch_unwind(AssertUnwindSafe(f)) {
            Ok(r) => r,
            Err(_) => Err("polars が途中で止まりました".into()),
        }
    }

    /// The values of a column as a Series (empty is null). With `fold_case`, a text column is
    /// lower-cased, which is how the sort compares texts without regard to case.
    fn column_series(store: &Store, name: &str, fold_case: bool) -> Series {
        let name: PlSmallStr = name.into();
        match store {
            Store::Number(v) => {
                Float64Chunked::from_iter_options(name, v.iter().map(|x| if x.is_nan() { None } else { Some(*x) }))
                    .into_series()
            }
            Store::Text(t) => {
                if fold_case {
                    // Each word is folded once, not once for each row
                    let folded: Vec<String> = t.words.iter().map(|w| w.to_lowercase()).collect();
                    StringChunked::from_iter_options(
                        name,
                        t.codes.iter().map(|c| if *c == 0 { None } else { Some(folded[*c as usize - 1].as_str()) }),
                    )
                    .into_series()
                } else {
                    StringChunked::from_iter_options(
                        name,
                        t.codes.iter().map(|c| if *c == 0 { None } else { Some(&*t.words[*c as usize - 1]) }),
                    )
                    .into_series()
                }
            }
            Store::Logical(v) => BooleanChunked::from_iter_options(
                name,
                v.iter().map(|b| match b {
                    1 => Some(false),
                    2 => Some(true),
                    _ => None,
                }),
            )
            .into_series(),
        }
    }

    /// The values of a list as a Series of the type of the column. A value of another kind
    /// is left out; an empty value is null.
    fn values_series(store: &Store, name: &str, values: &[Value]) -> Series {
        let name: PlSmallStr = name.into();
        match store {
            Store::Number(_) => Float64Chunked::from_iter_options(
                name,
                values.iter().filter_map(|v| match v {
                    Value::Number(n) => Some(Some(*n)),
                    Value::Empty => Some(None),
                    _ => None,
                }),
            )
            .into_series(),
            Store::Text(_) => StringChunked::from_iter_options(
                name,
                values.iter().filter_map(|v| match v {
                    Value::Text(s) => Some(Some(s.as_str())),
                    Value::Empty => Some(None),
                    _ => None,
                }),
            )
            .into_series(),
            Store::Logical(_) => BooleanChunked::from_iter_options(
                name,
                values.iter().filter_map(|v| match v {
                    Value::Bool(b) => Some(Some(*b)),
                    Value::Empty => Some(None),
                    _ => None,
                }),
            )
            .into_series(),
        }
    }

    impl DataTable {
        /// Sorts all the data rows by the keys, the first key being the strongest. A key is a
        /// column and whether it goes up. Empty values go last, up or down. Equal rows keep
        /// their order. Texts compare without regard to case unless `case_sensitive`.
        /// Returns whether the order changed; the table is not touched when it did not.
        pub fn sort_rows(&mut self, keys: &[(usize, bool)], case_sensitive: bool) -> Result<bool, String> {
            if keys.is_empty() || self.rows < 2 {
                return Ok(false);
            }
            if let Some((c, _)) = keys.iter().find(|(c, _)| *c >= self.cols.len()) {
                return Err(format!("{} 番目の列は、この表にありません。", c + 1));
            }
            let perm = self.sort_order(keys, case_sensitive)?;
            if perm.iter().enumerate().all(|(i, p)| i == *p as usize) {
                return Ok(false);
            }
            for col in &mut self.cols {
                match &mut col.store {
                    Store::Number(v) => *v = perm.iter().map(|i| v[*i as usize]).collect(),
                    Store::Text(t) => t.codes = perm.iter().map(|i| t.codes[*i as usize]).collect(),
                    Store::Logical(v) => *v = perm.iter().map(|i| v[*i as usize]).collect(),
                }
            }
            Ok(true)
        }

        /// The row that goes first, second, ... in the sorted table (indexes of data rows).
        fn sort_order(&self, keys: &[(usize, bool)], case_sensitive: bool) -> Result<Vec<u32>, String> {
            guarded(|| {
                let names: Vec<String> = (0..keys.len()).map(|i| format!("k{i}")).collect();
                let mut cols: Vec<Column> = keys
                    .iter()
                    .zip(&names)
                    .map(|((c, _), n)| column_series(&self.cols[*c].store, n, !case_sensitive).into_column())
                    .collect();
                let idx = UInt32Chunked::from_vec("__i".into(), (0..self.rows as u32).collect());
                cols.push(idx.into_series().into_column());
                let df = DataFrame::new(self.rows, cols).map_err(|e| first_line(&e))?;
                let opts = SortMultipleOptions::new()
                    .with_order_descending_multi(keys.iter().map(|(_, asc)| !*asc).collect::<Vec<_>>())
                    .with_nulls_last(true)
                    .with_maintain_order(true);
                let sorted = df.sort(names, opts).map_err(|e| first_line(&e))?;
                let col = sorted.column("__i").map_err(|e| first_line(&e))?;
                let ca = col.as_materialized_series().u32().map_err(|e| first_line(&e))?;
                Ok(ca.into_no_null_iter().collect())
            })
        }

        /// The distinct values of a column with how many rows hold each (empty is
        /// `Value::Empty`). With `rows`, only the data rows that are true there count. The
        /// order of the result is not defined.
        pub fn distinct_counts(&self, col: usize, rows: Option<&[bool]>) -> Result<Vec<(Value, usize)>, String> {
            let Some(c) = self.cols.get(col) else {
                return Err(format!("{} 番目の列は、この表にありません。", col + 1));
            };
            if rows.is_some_and(|m| m.len() != self.rows) {
                return Err("行の印の数が、表の行数と合いません。".into());
            }
            guarded(|| {
                let mut s = column_series(&c.store, "v", false);
                if let Some(m) = rows {
                    s = s.filter(&BooleanChunked::from_slice("m".into(), m)).map_err(|e| first_line(&e))?;
                }
                let df = s.value_counts(false, false, "__n".into(), false).map_err(|e| first_line(&e))?;
                let counts = df.column("__n").map_err(|e| first_line(&e))?.cast(&DataType::UInt64).map_err(|e| first_line(&e))?;
                let counts = counts.u64().map_err(|e| first_line(&e))?;
                let vals = df.column("v").map_err(|e| first_line(&e))?;
                let mut out: Vec<(Value, usize)> = Vec::with_capacity(df.height());
                match &c.store {
                    Store::Number(_) => {
                        let v = vals.f64().map_err(|e| first_line(&e))?;
                        for (x, n) in v.iter().zip(counts.iter()) {
                            out.push((x.map_or(Value::Empty, Value::Number), n.unwrap_or(0) as usize));
                        }
                    }
                    Store::Text(_) => {
                        let v = vals.str().map_err(|e| first_line(&e))?;
                        for (x, n) in v.iter().zip(counts.iter()) {
                            out.push((x.map_or(Value::Empty, |s| Value::Text(s.to_string())), n.unwrap_or(0) as usize));
                        }
                    }
                    Store::Logical(_) => {
                        let v = vals.bool().map_err(|e| first_line(&e))?;
                        for (x, n) in v.iter().zip(counts.iter()) {
                            out.push((x.map_or(Value::Empty, Value::Bool), n.unwrap_or(0) as usize));
                        }
                    }
                }
                Ok(out)
            })
        }

        /// For every data row, whether its value in the column is one of `keep` (`Value::Empty`
        /// stands for the empty value). Values of another kind than the column's match nothing.
        pub fn rows_in(&self, col: usize, keep: &[Value]) -> Result<Vec<bool>, String> {
            let Some(c) = self.cols.get(col) else {
                return Err(format!("{} 番目の列は、この表にありません。", col + 1));
            };
            guarded(|| {
                let s = column_series(&c.store, "v", false);
                let set = values_series(&c.store, "set", keep);
                // One list that every row is looked up in
                let set = set.implode().map_err(|e| first_line(&e))?.into_series();
                let m = is_in(&s, &set, true).map_err(|e| first_line(&e))?;
                Ok(m.iter().map(|b| b == Some(true)).collect())
            })
        }
    }
}

#[cfg(not(feature = "polars"))]
impl DataTable {
    /// Sorting needs polars, which this build does not have.
    pub fn sort_rows(&mut self, _keys: &[(usize, bool)], _case_sensitive: bool) -> Result<bool, String> {
        Err("この版では並べ替えできません(polars が入っていません)".into())
    }

    /// The distinct values of a column need polars, which this build does not have.
    pub fn distinct_counts(&self, _col: usize, _rows: Option<&[bool]>) -> Result<Vec<(Value, usize)>, String> {
        Err("この版では絞り込みできません(polars が入っていません)".into())
    }

    /// The rows of a filter need polars, which this build does not have.
    pub fn rows_in(&self, _col: usize, _keep: &[Value]) -> Result<Vec<bool>, String> {
        Err("この版では絞り込みできません(polars が入っていません)".into())
    }
}
