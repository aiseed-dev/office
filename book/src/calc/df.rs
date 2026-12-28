//! **`=df(...)` — column definitions.** A formula that belongs to a column of a
//! table instead of to one cell.
//!
//! `=df(売上[金額] = 売上[単価] * 売上[数量], 税率 = 0.1, ...)`. When the left
//! side is `表[列]`, the definition fills every row of that column; a column
//! that is not there yet is added at the right end of the table. When the left
//! side is a plain name, it is a constant that the other definitions of the
//! same df cell can use.
//!
//! The right side is written the way polars is written in Python and is
//! computed with Rust polars, one column at a time (DESIGN "df is computed with
//! Rust polars"). The text is read by `df_syntax.rs` and computed by
//! `df_eval.rs`; this file collects the definitions, and `df/fill.rs` orders
//! them by what they read and writes the results back.
//!
//! A df cell may be written anywhere on the sheet. At every recalculation the
//! definitions of the sheet are collected first and the columns are filled in
//! the order they depend on each other; then the ordinary formulas are
//! calculated (`recalc_pass_iter` in `run.rs` calls [`apply`] first).
//!
//! The cell shows the names of the columns it defines (`売上[金額], 売上[税額]`),
//! or why a definition could not be used. The values go to the table.
//!
//! Where the table is:
//!
//! - an ordinary table of the same sheet: the cells of the column are replaced
//!   by values (a new column is appended at the right end of the table);
//! - a large table (`Sheet::data`) of another sheet: the column is queued here
//!   and `recalc_book` writes it into the table after the sheet is calculated;
//! - an ordinary table of another sheet: refused.

use std::collections::HashMap;

use crate::grid::Grid;
use crate::{Pos, Sheet, Value};

pub use super::df_syntax::is_df_formula;
use super::df_syntax::{parse_df, Ast, Lhs};

#[cfg(feature = "polars")]
mod fill;

/// A column computed for a large table of another sheet, waiting to be written.
#[cfg(feature = "polars")]
pub(super) struct Queued {
    table: String,
    col: String,
    values: crate::ColumnValues,
    is_date: bool,
}

#[cfg(feature = "polars")]
thread_local! {
    static QUEUE: std::cell::RefCell<Vec<Queued>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Forget the columns queued before (a recalculation starts clean).
pub(super) fn clear_queue() {
    #[cfg(feature = "polars")]
    QUEUE.with(|q| q.borrow_mut().clear());
}

/// Write the queued columns into the large tables of the book. Returns
/// whether any table changed.
pub(super) fn flush_queue(book: &mut crate::Book) -> bool {
    #[cfg(feature = "polars")]
    {
        let items: Vec<Queued> = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
        let mut changed = false;
        for q in items {
            let Some(sheet) = book.sheets.iter_mut().find(|s| s.data.is_some() && s.name == q.table) else {
                continue;
            };
            if sheet.data.as_ref().is_some_and(|d| d.column_is(&q.col, &q.values)) {
                continue;
            }
            let r = sheet.edit_data(|d| {
                // A date column gets the date format, unless it has a format already
                let fmt = q.is_date.then(|| crate::CellFormat {
                    number_format: Some("yyyy-mm-dd".into()),
                    ..Default::default()
                });
                let fmt = fmt.filter(|_| {
                    d.col_index(&q.col).and_then(|i| d.format(i)).is_none_or(|f| f.number_format.is_none())
                });
                d.set_column(&q.col, q.values.clone(), fmt)
            });
            changed |= r.unwrap_or(false);
        }
        changed
    }
    #[cfg(not(feature = "polars"))]
    {
        let _ = book;
        false
    }
}

/// One definition.
#[cfg_attr(not(feature = "polars"), allow(dead_code))]
struct Def {
    /// The cell that holds it
    at: Pos,
    lhs: Lhs,
    rhs: Result<Ast, String>,
    /// The columns the right side reads: (table, column)
    refs: Vec<(String, String)>,
    /// The names the right side uses
    idents: Vec<String>,
}

/// The columns and names a right side uses. `own` is the table of the left side.
/// A column of another table outside `.replace_strict(...)`, `.replace(...)` and
/// `.is_in(...)` is an error.
#[cfg(feature = "polars")]
fn collect_refs(
    a: &Ast,
    own: &str,
    in_lookup: bool,
    refs: &mut Vec<(String, String)>,
    idents: &mut Vec<String>,
) -> Result<(), String> {
    match a {
        Ast::Col { table, col } => {
            let tb = table.as_deref().unwrap_or(own);
            if tb != own && !in_lookup {
                return Err(format!(
                    "別の表の列は、.replace_strict(...)、.replace(...)、.is_in(...) の中でだけ使えます({tb}[{col}])"
                ));
            }
            refs.push((tb.to_string(), col.clone()));
        }
        Ast::Ident(n) => idents.push(n.clone()),
        Ast::List(v) => {
            for x in v {
                collect_refs(x, own, in_lookup, refs, idents)?;
            }
        }
        Ast::Unary(_, x) => collect_refs(x, own, in_lookup, refs, idents)?,
        Ast::Bin(_, x, y) => {
            collect_refs(x, own, in_lookup, refs, idents)?;
            collect_refs(y, own, in_lookup, refs, idents)?;
        }
        Ast::When { branches, otherwise } => {
            for (c, v) in branches {
                collect_refs(c, own, in_lookup, refs, idents)?;
                collect_refs(v, own, in_lookup, refs, idents)?;
            }
            if let Some(o) = otherwise {
                collect_refs(o, own, in_lookup, refs, idents)?;
            }
        }
        Ast::Call { recv, ns, name, args, kwargs } => {
            collect_refs(recv, own, in_lookup, refs, idents)?;
            let lookup = in_lookup || ns.is_none() && matches!(name.as_str(), "replace_strict" | "replace" | "is_in");
            for x in args {
                collect_refs(x, own, lookup, refs, idents)?;
            }
            for (_, x) in kwargs {
                collect_refs(x, own, lookup, refs, idents)?;
            }
        }
        Ast::Num(_) | Ast::Str(_) | Ast::Bool(_) | Ast::Null | Ast::Dtype(_) => {}
    }
    Ok(())
}

/// The cell's name, with the letters of the column taken from the address.
#[cfg(feature = "polars")]
fn column_letters(c: u32) -> String {
    Pos::new(0, c).a1().chars().filter(|ch| ch.is_ascii_alphabetic()).collect()
}

/// Collect the df of the sheet and fill the columns in the order they depend on
/// each other. Returns whether a value moved. The value of the df cell itself
/// is put here too.
pub(super) fn apply(
    sheet: &mut Sheet,
    others: &[&dyn Grid],
    sheet_at: usize,
    book_path: &str,
    date1904: bool,
) -> bool {
    let _ = (sheet_at, book_path);
    // The df cells, in the order of their places (so the places in messages are stable)
    let mut cells: Vec<(Pos, String)> = sheet
        .cells
        .iter()
        .filter_map(|(p, c)| c.formula.as_ref().filter(|f| is_df_formula(f)).map(|f| (*p, f.clone())))
        .collect();
    cells.sort_by_key(|(p, _)| (p.row, p.col));
    if cells.is_empty() {
        return false;
    }

    // The error of each cell (the first one is shown)
    let mut errors: HashMap<Pos, String> = HashMap::new();
    let note = |errors: &mut HashMap<Pos, String>, at: Pos, msg: String| {
        errors.entry(at).or_insert(msg);
    };

    // 1. Read
    let mut defs: Vec<Def> = Vec::new();
    for (p, f) in &cells {
        match parse_df(f) {
            Ok(ds) => defs.extend(ds.into_iter().map(|d| Def {
                at: *p,
                lhs: d.lhs,
                rhs: d.rhs,
                refs: Vec::new(),
                idents: Vec::new(),
            })),
            Err(e) => note(&mut errors, *p, e),
        }
    }

    #[cfg(not(feature = "polars"))]
    {
        let _ = (&defs, others, date1904);
        let mut changed = false;
        for (p, _) in &cells {
            let v = Value::Error("この版では df を計算できません(polars が入っていません)".into());
            if let Some(c) = sheet.cells.get_mut(p) {
                if c.value != v {
                    c.value = v;
                    changed = true;
                }
            }
        }
        changed
    }
    #[cfg(feature = "polars")]
    fill::fill(sheet, others, date1904, &cells, defs, errors)
}
