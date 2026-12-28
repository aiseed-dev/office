//! Computes the definitions of the df cells of a sheet, in the order they depend on each other

use std::collections::HashSet;

use super::super::df_eval::{values_of_column, Computed, DfErr, Engine, Where};
use super::*;

/// (table, column)
type Column = (String, String);

/// What finds a definition: a column is one for the whole sheet, a name is one for its df cell
type Key = (Option<Pos>, Lhs);

fn key_of(d: &Def) -> Key {
    match &d.lhs {
        Lhs::Column { .. } => (None, d.lhs.clone()),
        Lhs::Name(_) => (Some(d.at), d.lhs.clone()),
    }
}

/// The definitions of a sheet while they are computed
struct Fill<'a> {
    others: &'a [&'a dyn Grid],
    engine: Engine,
    defs: Vec<Def>,
    /// The definitions that cannot be used
    dead: HashSet<usize>,
    /// The error of each df cell (the first one is shown)
    errors: HashMap<Pos, String>,
    /// The constants each df cell has defined so far
    consts: HashMap<Pos, HashMap<String, Value>>,
}

/// Fills the columns, and puts into each df cell what it shows. True when a value moved
pub(super) fn fill(
    sheet: &mut Sheet,
    others: &[&dyn Grid],
    date1904: bool,
    cells: &[(Pos, String)],
    defs: Vec<Def>,
    errors: HashMap<Pos, String>,
) -> bool {
    let mut run = Fill { others, engine: Engine::new(date1904), defs, dead: HashSet::new(), errors, consts: HashMap::new() };
    run.refuse_doubles();
    run.check_right_sides(sheet);
    let deps = run.dependencies();
    let order = run.order(&deps);
    let mut changed = false;
    for i in order {
        if run.dead.contains(&i) {
            continue;
        }
        // A definition that uses a failed one is not used either
        let done = match deps[i].iter().find(|j| run.dead.contains(j)) {
            Some(j) => Err(format!("{} は、エラーになった {} を使っています", run.defs[i].lhs.text(), run.defs[*j].lhs.text())),
            None => run.compute(sheet, i),
        };
        match done {
            Ok(moved) => changed |= moved,
            Err(why) => run.refuse(i, why),
        }
    }
    run.show(sheet, cells) || changed
}

impl Fill<'_> {
    fn refuse(&mut self, i: usize, why: String) {
        self.errors.entry(self.defs[i].at).or_insert(why);
        self.dead.insert(i);
    }

    /// What is defined twice: neither of the two is used
    fn refuse_doubles(&mut self) {
        let mut seen: HashMap<Key, Pos> = HashMap::new();
        for i in 0..self.defs.len() {
            let d = &self.defs[i];
            let Some(first) = seen.get(&key_of(d)).copied() else {
                seen.insert(key_of(d), d.at);
                continue;
            };
            let msg = format!("{} を2回定義しています({} と {})", d.lhs.text(), first.a1(), d.at.a1());
            let one = self.defs.iter().position(|e| e.at == first && e.lhs == d.lhs);
            self.errors.entry(first).or_insert(msg.clone());
            self.refuse(i, msg);
            self.dead.extend(one);
        }
    }

    /// The tables and columns of the right sides exist, and nothing refused is written there
    fn check_right_sides(&mut self, sheet: &Sheet) {
        let defined: HashSet<Column> = self
            .defs
            .iter()
            .filter_map(|d| match &d.lhs {
                Lhs::Column { table, col } => Some((table.clone(), col.clone())),
                Lhs::Name(_) => None,
            })
            .collect();
        for i in 0..self.defs.len() {
            if self.dead.contains(&i) {
                continue;
            }
            match check(&mut self.engine, sheet, self.others, &self.defs[i], &defined) {
                Ok((refs, idents)) => {
                    self.defs[i].refs = refs;
                    self.defs[i].idents = idents;
                }
                Err(why) => self.refuse(i, why),
            }
        }
    }

    /// The definitions each one uses. Those that failed are among them, so that the ones that
    /// use them are refused too
    fn dependencies(&self) -> Vec<Vec<usize>> {
        let index: HashMap<Key, usize> = self.defs.iter().enumerate().map(|(i, d)| (key_of(d), i)).collect();
        self.defs
            .iter()
            .map(|d| {
                let columns = d.refs.iter().map(|(t, c)| (None, Lhs::Column { table: t.clone(), col: c.clone() }));
                let names = d.idents.iter().map(|n| (Some(d.at), Lhs::Name(n.clone())));
                columns.chain(names).filter_map(|k| index.get(&k).copied()).collect()
            })
            .collect()
    }

    /// The definitions, each after those it uses. The ones that use each other in a loop are
    /// refused.
    ///
    /// A depth-first walk with its frames (definition, the next one it uses) on the heap:
    /// definitions that each use the previous one can be as many as the file holds, so the walk
    /// must not use one level of the thread's stack for each.
    fn order(&mut self, deps: &[Vec<usize>]) -> Vec<usize> {
        #[derive(Clone, Copy, PartialEq)]
        enum Seen {
            No,
            /// Being walked: coming back to it is a loop
            Open,
            Done,
        }
        let mut seen = vec![Seen::No; self.defs.len()];
        let mut order: Vec<usize> = Vec::new();
        for start in 0..self.defs.len() {
            let mut frames: Vec<(usize, usize)> = Vec::new();
            let mut pending = Some(start);
            loop {
                if let Some(i) = pending.take() {
                    if seen[i] == Seen::Done || self.dead.contains(&i) {
                        // Already done, or already refused
                    } else if seen[i] == Seen::Open {
                        let from = frames.iter().position(|(s, _)| *s == i).unwrap_or(0);
                        self.refuse_loop(&frames[from..], i);
                    } else {
                        seen[i] = Seen::Open;
                        frames.push((i, 0));
                    }
                }
                let Some(top) = frames.last_mut() else { break };
                if let Some(next) = deps[top.0].get(top.1) {
                    pending = Some(*next);
                    top.1 += 1;
                    continue;
                }
                let i = top.0;
                frames.pop();
                seen[i] = Seen::Done;
                if !self.dead.contains(&i) {
                    order.push(i);
                }
            }
        }
        order
    }

    fn refuse_loop(&mut self, ring: &[(usize, usize)], back_to: usize) {
        let mut names: Vec<String> = ring.iter().map(|(j, _)| self.defs[*j].lhs.text()).collect();
        names.push(self.defs[back_to].lhs.text());
        let msg = format!("定義が循環しています({})", names.join(" → "));
        for (j, _) in ring {
            self.refuse(*j, msg.clone());
        }
    }

    /// One definition. True when a value of the sheet moved
    fn compute(&mut self, sheet: &mut Sheet, i: usize) -> Result<bool, String> {
        let d = &self.defs[i];
        let Ok(rhs) = &d.rhs else { return Ok(false) };
        let lets = self.consts.get(&d.at);
        let failed = |e: DfErr| match e {
            DfErr::Static(m) => m,
            DfErr::Polars(m) => format!("{} の計算でエラーになりました: {m}", d.lhs.text()),
        };
        let (table, col) = match &d.lhs {
            Lhs::Name(n) => {
                let v = self.engine.run_const(sheet, self.others, rhs, lets).map_err(failed)?;
                self.consts.entry(d.at).or_default().insert(n.clone(), v);
                return Ok(false);
            }
            Lhs::Column { table, col } => (table, col),
        };
        let Some((place, _)) = self.engine.kind(sheet, self.others, table) else { return Ok(false) };
        let mut moved = false;
        match place {
            Where::Own => {
                let to = place_of(sheet, table, col).map_err(|c| {
                    format!("{} を足す場所({} 列)が空いていません", d.lhs.text(), column_letters(c))
                })?;
                let comp = self.engine.run_column(sheet, self.others, table, rhs, lets).map_err(failed)?;
                moved = put_column(sheet, &to, col, &comp);
                self.engine.store(table, col, &comp.values);
            }
            Where::OtherLarge => {
                let comp = self.engine.run_column(sheet, self.others, table, rhs, lets).map_err(failed)?;
                self.engine.store(table, col, &comp.values);
                QUEUE.with(|q| {
                    let mut q = q.borrow_mut();
                    q.retain(|x| !(x.table == *table && x.col == *col));
                    q.push(Queued { table: table.clone(), col: col.clone(), values: comp.values, is_date: comp.is_date });
                });
            }
            // Refused by `check`
            Where::OtherOrdinary => {}
        }
        Ok(moved)
    }

    /// What the df cells show: the message when there is one, else the names of the defined
    /// columns, or of the constants of a cell that defines no column
    fn show(&self, sheet: &mut Sheet, cells: &[(Pos, String)]) -> bool {
        let mut changed = false;
        for (p, _) in cells {
            let v = match self.errors.get(p) {
                Some(e) => Value::Error(e.clone()),
                None => {
                    let own: Vec<&Def> = self.defs.iter().filter(|d| d.at == *p).collect();
                    let is_column = |d: &&Def| matches!(d.lhs, Lhs::Column { .. });
                    let columns = own.iter().any(&is_column);
                    let shown: Vec<String> =
                        own.into_iter().filter(|d| !columns || is_column(d)).map(|d| d.lhs.text()).collect();
                    Value::Text(shown.join(", "))
                }
            };
            if let Some(c) = sheet.cells.get_mut(p).filter(|c| c.value != v) {
                c.value = v;
                changed = true;
            }
        }
        changed
    }
}

/// The columns and names that the right side of a definition uses, or why it cannot be used
fn check(
    engine: &mut Engine,
    sheet: &Sheet,
    others: &[&dyn Grid],
    d: &Def,
    defined: &HashSet<Column>,
) -> Result<(Vec<Column>, Vec<String>), String> {
    let rhs = d.rhs.as_ref().map_err(|e| e.clone())?;
    // The right side of a name takes no column at all. All of them are collected here, so that
    // the message below says that, and not where another table may stand
    let (own, any_table) = match &d.lhs {
        Lhs::Column { table, .. } => (table.as_str(), false),
        Lhs::Name(_) => ("", true),
    };
    let (mut refs, mut idents) = (Vec::new(), Vec::new());
    collect_refs(rhs, own, any_table, &mut refs, &mut idents)?;
    let table = match &d.lhs {
        Lhs::Column { table, .. } => table,
        Lhs::Name(n) if !refs.is_empty() => {
            return Err(format!("名前 {n} の右辺には列を書けません(列の定義は 表[列] = 数式 と書きます)"));
        }
        Lhs::Name(_) => return Ok((refs, idents)),
    };
    match engine.kind(sheet, others, table) {
        None => return Err(format!("表 {table} が見つかりません")),
        Some((Where::OtherOrdinary, _)) => {
            return Err(format!(
                "表 {table} は別のシートにあります。df は、同じシートの表と、大きな表の列を計算できます"
            ));
        }
        Some((Where::Own, t)) if !t.header => {
            return Err(format!("表 {table} に見出しの行が無いので、列を名前で引けません"));
        }
        Some(_) => {}
    }
    for column in &refs {
        let (tb, c) = column;
        if engine.kind(sheet, others, tb).is_none() {
            return Err(format!("表 {tb} が見つかりません"));
        }
        if !engine.has_column(sheet, others, tb, c) && !defined.contains(column) {
            return Err(format!("{tb}[{c}] が見つかりません"));
        }
    }
    Ok((refs, idents))
}

/// Where the values of a column go
struct Place {
    /// The table in the list of the sheet
    table: usize,
    /// The row of the headings
    head: u32,
    col: u32,
    /// The column is not there yet
    new: bool,
}

/// The column of the table as it is now (earlier definitions may have widened it), or a new one
/// at its right end. A new one needs free cells: `Err` has the column that has none
fn place_of(sheet: &Sheet, table: &str, col: &str) -> Result<Place, u32> {
    let ti = sheet.tables.iter().position(|x| x.name == *table).expect("the engine found it");
    let t = &sheet.tables[ti];
    let head = t.a.row;
    if let Some(c) = (t.a.col..=t.b.col).find(|c| sheet.value(Pos::new(head, *c)).display() == *col) {
        return Ok(Place { table: ti, head, col: c, new: false });
    }
    let c = t.b.col + 1;
    let taken = (head..=t.b.row)
        .any(|r| sheet.cells.get(&Pos::new(r, c)).is_some_and(|x| x.formula.is_some() || !x.value.is_empty()));
    if taken { Err(c) } else { Ok(Place { table: ti, head, col: c, new: true }) }
}

/// Writes the values, and the heading of a new column. True when a cell changed
fn put_column(sheet: &mut Sheet, to: &Place, name: &str, comp: &Computed) -> bool {
    let mut changed = false;
    if to.new {
        let head = Pos::new(to.head, to.col);
        let fmt = sheet.cells.get(&head).map(|x| x.fmt.clone()).unwrap_or_default();
        sheet.set(head, crate::Cell { formula: None, value: Value::Text(name.to_string()), fmt });
        sheet.tables[to.table].b.col = to.col;
        changed = true;
    }
    for (k, v) in values_of_column(&comp.values).into_iter().enumerate() {
        let p = Pos::new(to.head + 1 + k as u32, to.col);
        let old = sheet.cells.get(&p);
        if old.map_or(v.is_empty(), |x| x.formula.is_none() && x.value == v) {
            continue;
        }
        let mut fmt = old.map(|x| x.fmt.clone()).unwrap_or_default();
        if comp.is_date && old.is_none() {
            fmt.number_format = Some("yyyy-mm-dd".into());
        }
        sheet.set(p, crate::Cell { formula: None, value: v, fmt });
        changed = true;
    }
    changed
}
