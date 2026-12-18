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
//! computed with Rust polars, one column at a time (SEKKEI "df is computed with
//! Rust polars"). The text is read by `df_syntax.rs` and computed by
//! `df_eval.rs`; this file collects the definitions, orders them by what they
//! read and writes the results back.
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

/// Does this sheet have a df cell that names this table (`売上[`)?
pub(super) fn names_table(sheet: &Sheet, table: &str) -> bool {
    let needle = format!("{table}[");
    sheet
        .cells
        .values()
        .any(|c| c.formula.as_ref().is_some_and(|f| is_df_formula(f) && f.contains(&needle)))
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
                    "別の表の列は、.replace_strict(...) か .is_in(...) の中でだけ使えます({tb}[{col}])"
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
    fill(sheet, others, date1904, &cells, defs, errors)
}

#[cfg(feature = "polars")]
fn fill(
    sheet: &mut Sheet,
    others: &[&dyn Grid],
    date1904: bool,
    cells: &[(Pos, String)],
    mut defs: Vec<Def>,
    mut errors: HashMap<Pos, String>,
) -> bool {
    use std::collections::HashSet;

    use super::df_eval::{values_of_column, DfErr, Engine, Where};
    let note = |errors: &mut HashMap<Pos, String>, at: Pos, msg: String| {
        errors.entry(at).or_insert(msg);
    };
    let mut engine = Engine::new(date1904);

    // 2. Defined twice. A column is one for the whole sheet; a name is one for its df cell
    let mut seen: HashMap<(Option<Pos>, Lhs), Pos> = HashMap::new();
    let mut dead: HashSet<usize> = HashSet::new();
    for (i, d) in defs.iter().enumerate() {
        let scope = match &d.lhs {
            Lhs::Column { .. } => None,
            Lhs::Name(_) => Some(d.at),
        };
        match seen.get(&(scope, d.lhs.clone())) {
            Some(first) => {
                let msg = format!("{} を2回定義しています({} と {})", d.lhs.text(), first.a1(), d.at.a1());
                note(&mut errors, *first, msg.clone());
                note(&mut errors, d.at, msg);
                dead.insert(i);
                // The first one is not used either
                if let Some(j) = defs.iter().position(|e| e.at == *first && e.lhs == d.lhs) {
                    dead.insert(j);
                }
            }
            None => {
                seen.insert((scope, d.lhs.clone()), d.at);
            }
        }
    }

    // 3. Check the right sides: the tables and columns exist, nothing refused is written
    let defined_cols: HashSet<(String, String)> = defs
        .iter()
        .filter_map(|d| match &d.lhs {
            Lhs::Column { table, col } => Some((table.clone(), col.clone())),
            Lhs::Name(_) => None,
        })
        .collect();
    for (i, d) in defs.iter_mut().enumerate() {
        if dead.contains(&i) {
            continue;
        }
        let mut fail = |msg: String| {
            note(&mut errors, d.at, msg);
            dead.insert(i);
        };
        let rhs = match &d.rhs {
            Ok(r) => r,
            Err(e) => {
                fail(e.clone());
                continue;
            }
        };
        let own = match &d.lhs {
            Lhs::Column { table, .. } => table.as_str(),
            Lhs::Name(_) => "",
        };
        let (mut refs, mut idents) = (Vec::new(), Vec::new());
        if let Err(e) = collect_refs(rhs, own, false, &mut refs, &mut idents) {
            fail(e);
            continue;
        }
        match &d.lhs {
            Lhs::Column { table, .. } => {
                match engine.kind(sheet, others, table) {
                    None => {
                        fail(format!("表 {table} が見つかりません"));
                        continue;
                    }
                    Some((Where::OtherOrdinary, _)) => {
                        fail(format!(
                            "表 {table} は別のシートにあります。df は、同じシートの表と、大きな表の列を計算できます"
                        ));
                        continue;
                    }
                    Some((Where::Own, t)) if !t.header => {
                        fail(format!("表 {table} に見出しの行が無いので、列を名前で引けません"));
                        continue;
                    }
                    Some(_) => {}
                }
                let mut bad = None;
                for (tb, c) in &refs {
                    if engine.kind(sheet, others, tb).is_none() {
                        bad = Some(format!("表 {tb} が見つかりません"));
                        break;
                    }
                    if !engine.has_column(sheet, others, tb, c) && !defined_cols.contains(&(tb.clone(), c.clone())) {
                        bad = Some(format!("{tb}[{c}] が見つかりません"));
                        break;
                    }
                }
                if let Some(msg) = bad {
                    fail(msg);
                    continue;
                }
            }
            Lhs::Name(n) => {
                if !refs.is_empty() {
                    fail(format!("名前 {n} の右辺には列を書けません(列の定義は 表[列] = 数式 と書きます)"));
                    continue;
                }
            }
        }
        d.refs = refs;
        d.idents = idents;
    }

    // 4. The order. A column is found by (table, column), a name by (cell, name)
    let key_of = |d: &Def| -> (Option<Pos>, Lhs) {
        match &d.lhs {
            Lhs::Column { .. } => (None, d.lhs.clone()),
            Lhs::Name(_) => (Some(d.at), d.lhs.clone()),
        }
    };
    // The definitions that failed are in the index too, so that the ones that
    // use them can be found and refused in 5
    let index: HashMap<(Option<Pos>, Lhs), usize> =
        defs.iter().enumerate().map(|(i, d)| (key_of(d), i)).collect();
    let deps: Vec<Vec<usize>> = defs
        .iter()
        .map(|d| {
            let mut out = Vec::new();
            for (tb, c) in &d.refs {
                if let Some(j) = index.get(&(None, Lhs::Column { table: tb.clone(), col: c.clone() })) {
                    out.push(*j);
                }
            }
            for n in &d.idents {
                if let Some(j) = index.get(&(Some(d.at), Lhs::Name(n.clone()))) {
                    out.push(*j);
                }
            }
            out
        })
        .collect();
    // Order the definitions depth first. 0 = not visited, 1 = being visited
    // (coming back to it is a loop), 2 = done.
    let mut state = vec![0u8; defs.len()];
    let mut order: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    // The arguments are not bundled, so that the caller shows what it passes.
    #[allow(clippy::too_many_arguments)]
    fn visit(
        i: usize,
        defs: &[Def],
        deps: &[Vec<usize>],
        state: &mut [u8],
        order: &mut Vec<usize>,
        stack: &mut Vec<usize>,
        dead: &mut HashSet<usize>,
        errors: &mut HashMap<Pos, String>,
    ) {
        // A depth-first walk on a stack of frames (definition, the next
        // dependency to visit) on the heap. Definitions that each use the
        // previous one can be as many as the file holds, so the walk must not
        // use one level of the thread's stack per definition.
        let mut frames: Vec<(usize, usize)> = Vec::new();
        let mut pending = Some(i);
        loop {
            if let Some(i) = pending.take() {
                if state[i] == 2 || dead.contains(&i) {
                    // already done, or already refused
                } else if state[i] == 1 {
                    // A loop. The part of `stack` from `i` on is the loop.
                    let from = stack.iter().position(|s| *s == i).unwrap_or(0);
                    let ring: Vec<usize> = stack[from..].to_vec();
                    let mut names: Vec<String> = ring.iter().map(|j| defs[*j].lhs.text()).collect();
                    names.push(defs[i].lhs.text());
                    let msg = format!("定義が循環しています({})", names.join(" → "));
                    for j in ring {
                        errors.entry(defs[j].at).or_insert(msg.clone());
                        dead.insert(j);
                    }
                } else {
                    state[i] = 1;
                    stack.push(i);
                    frames.push((i, 0));
                }
            }
            let Some(top) = frames.last_mut() else { break };
            if top.1 < deps[top.0].len() {
                pending = Some(deps[top.0][top.1]);
                top.1 += 1;
                continue;
            }
            let (i, _) = frames.pop().expect("just looked at it");
            stack.pop();
            state[i] = 2;
            if !dead.contains(&i) {
                order.push(i);
            }
        }
    }
    for i in 0..defs.len() {
        visit(i, &defs, &deps, &mut state, &mut order, &mut stack, &mut dead, &mut errors);
    }

    // 5. Fill in order. A definition that uses a failed one is not used either
    let mut changed = false;
    let mut consts: HashMap<Pos, HashMap<String, Value>> = HashMap::new();
    for i in order {
        if dead.contains(&i) {
            continue;
        }
        let d = &defs[i];
        if let Some(j) = deps[i].iter().find(|j| dead.contains(j)) {
            note(&mut errors, d.at, format!("{} は、エラーになった {} を使っています", d.lhs.text(), defs[*j].lhs.text()));
            dead.insert(i);
            continue;
        }
        let Ok(rhs) = &d.rhs else { continue };
        let lets = consts.get(&d.at);
        let failed = |e: DfErr| match e {
            DfErr::Static(m) => m,
            DfErr::Polars(m) => format!("{} の計算でエラーになりました: {m}", d.lhs.text()),
        };
        match &d.lhs {
            Lhs::Name(n) => match engine.run_const(sheet, others, rhs, lets) {
                Ok(v) => {
                    consts.entry(d.at).or_default().insert(n.clone(), v);
                }
                Err(e) => {
                    note(&mut errors, d.at, failed(e));
                    dead.insert(i);
                }
            },
            Lhs::Column { table, col } => {
                let Some((place, _)) = engine.kind(sheet, others, table) else { continue };
                match place {
                    Where::Own => {
                        // The table as it is now: earlier definitions may have widened it
                        let ti = sheet.tables.iter().position(|x| x.name == *table).expect("found above");
                        let t = sheet.tables[ti].clone();
                        // An existing column, or a new one at the right end. A new one needs
                        // free cells.
                        let found = (t.a.col..=t.b.col)
                            .find(|c| sheet.value(Pos::new(t.a.row, *c)).display() == *col);
                        let c = found.unwrap_or(t.b.col + 1);
                        if found.is_none() {
                            let taken = (t.a.row..=t.b.row).any(|r| {
                                sheet
                                    .cells
                                    .get(&Pos::new(r, c))
                                    .map(|x| x.formula.is_some() || !x.value.is_empty())
                                    .unwrap_or(false)
                            });
                            if taken {
                                note(
                                    &mut errors,
                                    d.at,
                                    format!("{} を足す場所({} 列)が空いていません", d.lhs.text(), column_letters(c)),
                                );
                                dead.insert(i);
                                continue;
                            }
                        }
                        let comp = match engine.run_column(sheet, others, table, rhs, lets) {
                            Ok(c) => c,
                            Err(e) => {
                                note(&mut errors, d.at, failed(e));
                                dead.insert(i);
                                continue;
                            }
                        };
                        if found.is_none() {
                            let head = Pos::new(t.a.row, c);
                            let fmt = sheet.cells.get(&head).map(|x| x.fmt.clone()).unwrap_or_default();
                            sheet.set(head, crate::Cell { formula: None, value: Value::Text(col.clone()), fmt });
                            sheet.tables[ti].b.col = c;
                            changed = true;
                        }
                        let r0 = t.a.row + 1;
                        for (k, v) in values_of_column(&comp.values).into_iter().enumerate() {
                            let p = Pos::new(r0 + k as u32, c);
                            let old = sheet.cells.get(&p);
                            if old.map(|x| x.formula.is_none() && x.value == v).unwrap_or(v.is_empty()) {
                                continue;
                            }
                            let mut fmt = old.map(|x| x.fmt.clone()).unwrap_or_default();
                            if comp.is_date && old.is_none() {
                                fmt.number_format = Some("yyyy-mm-dd".into());
                            }
                            sheet.set(p, crate::Cell { formula: None, value: v, fmt });
                            changed = true;
                        }
                        engine.store(table, col, &comp.values);
                    }
                    Where::OtherLarge => {
                        let comp = match engine.run_column(sheet, others, table, rhs, lets) {
                            Ok(c) => c,
                            Err(e) => {
                                note(&mut errors, d.at, failed(e));
                                dead.insert(i);
                                continue;
                            }
                        };
                        engine.store(table, col, &comp.values);
                        QUEUE.with(|q| {
                            let mut q = q.borrow_mut();
                            q.retain(|x| !(x.table == *table && x.col == *col));
                            q.push(Queued { table: table.clone(), col: col.clone(), values: comp.values, is_date: comp.is_date });
                        });
                    }
                    // Refused in 3
                    Where::OtherOrdinary => {}
                }
            }
        }
    }

    // 6. What the df cell shows: the message when there is one, else the names of the defined columns
    for (p, _) in cells {
        let v = match errors.get(p) {
            Some(e) => Value::Error(e.clone()),
            None => {
                let cols: Vec<String> = defs
                    .iter()
                    .filter(|d| d.at == *p && matches!(d.lhs, Lhs::Column { .. }))
                    .map(|d| d.lhs.text())
                    .collect();
                let shown = if cols.is_empty() {
                    defs.iter().filter(|d| d.at == *p).map(|d| d.lhs.text()).collect::<Vec<_>>()
                } else {
                    cols
                };
                Value::Text(shown.join(", "))
            }
        };
        if let Some(c) = sheet.cells.get_mut(p) {
            if c.value != v {
                c.value = v;
                changed = true;
            }
        }
    }
    changed
}
