//! One pass of the recalculation of a sheet.
//!
//! The formulas are sorted into those with one answer, those whose answer spills, and the array
//! formulas of old with a fixed range ([`Formulas`]). The first are calculated each after the cells
//! it reads ([`Evaluator`]), then the arrays ([`Pass`]).
use super::*;
use std::collections::BTreeMap;

/// One pass. With `iter_mode` (iterative calculation) a circle of references is not #CIRC! but
/// goes on from the **values of the pass before**. Returns whether a value changed, and the
/// largest change of a number
pub(super) fn recalc_pass_iter(
    sheet: &mut Sheet,
    others: &[&dyn Grid],
    at: usize,
    iter_mode: bool,
    book_path: &str,
    date1904: bool,
    names: &Names,
) -> (bool, f64) {
    // A large-table sheet has no formulas and no cells to write to
    if sheet.data.is_some() {
        return (false, 0.0);
    }
    mark_python(sheet);
    // The columns that `=df(...)` defines come first: the other formulas read their values. The
    // value of the df cell itself (the names of the columns, or an error) is put here too
    let changed = super::super::df::apply(sheet, others, at, book_path, date1904);
    let around = Around { others, at, book_path, date1904, names };
    let found = Formulas::of(sheet, &around);
    let mut pass = Pass {
        around,
        volatile: found.volatile,
        changed,
        max_delta: 0.0,
        freed: shadows(sheet, &found.kept),
        spills: BTreeMap::new(),
        writes: Vec::new(),
        written: HashSet::new(),
    };
    for p in found.unknown {
        if let Some(c) = sheet.cells.get_mut(&p) {
            pass.changed = true;
            c.value = Value::Error("#NAME?".into());
        }
    }
    let answers = Evaluator::run(sheet, &around, iter_mode, found.plain);
    pass.put_answers(sheet, answers);
    // The arrays come after the other formulas. All their places are found first; then the old
    // ones are cleared and the new ones written
    for (origin, toks) in &found.spilling {
        pass.spill(sheet, *origin, toks);
    }
    for (origin, toks, size) in &found.fixed {
        pass.fill(sheet, *origin, toks, *size);
    }
    // A formula that was not calculated keeps the cells it had spilled into
    for o in &found.kept {
        if let Some(size) = sheet.spills.get(o) {
            pass.spills.insert(*o, *size);
        }
    }
    pass.clear(sheet);
    pass.write(sheet);
    pass.put_spills(sheet);
    (pass.changed, pass.max_delta)
}

/// Python cells are not calculated here: they keep the value that was calculated last. One that
/// was never calculated shows `#PY?` instead of nothing
fn mark_python(sheet: &mut Sheet) {
    for c in sheet.cells.values_mut() {
        if c.value.is_empty() && c.formula.as_ref().is_some_and(|f| is_py_formula(f)) {
            c.value = Value::Error("#PY?".into());
        }
    }
}

/// The cells that the arrays of the pass before spilled into, without the cells of the formulas
/// and without those that hold another value now: a person wrote there since.
/// **They are not cleared yet**: a formula that reads them would see them empty, and the smaller
/// answer would stand. An array may use these places again; the rest is cleared when all places
/// are known ([`Pass::clear`])
fn shadows(sheet: &Sheet, kept: &HashSet<Pos>) -> HashSet<Pos> {
    let stays: HashSet<Pos> = kept.iter().filter_map(|o| Some((o, sheet.spills.get(o)?))).flat_map(|(o, size)| cells_of(*o, *size)).collect();
    let own = |p: &Pos, mark: u64| sheet.cells.get(p).is_none_or(|c| c.value.is_empty() || c.value.print() == mark);
    sheet.spilled.iter().filter(|(p, mark)| !stays.contains(p) && own(p, **mark)).map(|(p, _)| *p).collect()
}

fn cells_of(o: Pos, (h, w): (u32, u32)) -> impl Iterator<Item = Pos> {
    (o.row..o.row + h).flat_map(move |r| (o.col..o.col + w).map(move |c| Pos::new(r, c)))
}

/// What the formulas read besides their own sheet
#[derive(Clone, Copy)]
struct Around<'a> {
    others: &'a [&'a dyn Grid],
    at: usize,
    book_path: &'a str,
    date1904: bool,
    names: &'a Names,
}

impl Around<'_> {
    fn array(&self, sheet: &Sheet, origin: Pos, toks: &[Tok]) -> Result<Vec<Vec<Value>>, Value> {
        eval_array(sheet, self.others, self.at, toks, origin, self.book_path, self.date1904, Some(self.names))
    }
}

/// The formulas of the sheet, by how they are calculated
#[derive(Default)]
struct Formulas {
    /// One answer each. No tokens when the text cannot be read
    plain: Vec<(Pos, Option<Vec<Tok>>)>,
    /// The answer spills into the cells beside
    spilling: Vec<(Pos, Vec<Tok>)>,
    /// Array formulas entered with Ctrl+Shift+Enter, with the size of their range
    fixed: Vec<(Pos, Vec<Tok>, (u32, u32))>,
    /// Those that are not calculated: they keep the value they have
    kept: HashSet<Pos>,
    /// Of these, those without a value: they use a name that cannot be calculated
    unknown: Vec<Pos>,
    /// RAND, NOW and TODAY change every time: they do not count as a change
    volatile: HashSet<Pos>,
}

impl Formulas {
    fn of(sheet: &Sheet, around: &Around) -> Formulas {
        let (names, at) = (around.names, around.at);
        let volatile_names = names.volatile();
        let mut out = Formulas::default();
        for (p, c) in &sheet.cells {
            let Some(f) = c.formula.as_ref().filter(|f| !is_py_formula(f) && !super::super::df::is_df_formula(f)) else {
                continue;
            };
            let (toks, named) = match names.expand(f, at, *p) {
                Ok(e) if e.keep || from_file(sheet, &c.value, &e.toks) => {
                    out.kept.insert(*p);
                    if c.value.is_empty() {
                        out.unknown.push(*p);
                    }
                    continue;
                }
                Ok(e) => (Some(e.toks), e.named),
                Err(_) => (None, false),
            };
            if has_any_ci(f, &["RAND", "NOW", "TODAY"]) || (named && names.formula_uses(f, at, &volatile_names)) {
                out.volatile.insert(*p);
            }
            // **An array formula of old (Ctrl+Shift+Enter) is always calculated as an array.**
            // =SUM(A1:A3*B1:B3) as an ordinary formula gives #VALUE! or the product of one pair.
            // Its range has the size the person gave it, so it does not spill
            match toks {
                toks if sheet.cse.contains_key(p) => out.fixed.push((*p, toks.unwrap_or_default(), sheet.cse[p])),
                Some(toks) if is_array_tokens(&toks) => out.spilling.push((*p, toks)),
                toks => out.plain.push((*p, toks)),
            }
        }
        out
    }
}

/// A function this engine does not have: a value that came from the file stays. The
/// cell may have moved since (a sort), so the formula and the value say which it is
fn from_file(sheet: &Sheet, value: &Value, toks: &[Tok]) -> bool {
    !value.is_empty() && super::super::names::unknown_call(toks) && {
        let shape = shape_of(toks);
        sheet.file_values.values().any(|k| k.ours == Ours::Unknown && k.shape == shape && k.file == *value)
    }
}

/// Calculates the formulas with one answer, each after the cells it reads
struct Evaluator<'a> {
    sheet: &'a Sheet,
    around: &'a Around<'a>,
    iter_mode: bool,
    /// The sheet's extent, taken once: it scans every cell, so asking for it
    /// per formula would make a recalculation quadratic
    extent: (u32, u32),
    /// The formulas. Their tokens are taken out when their turn comes
    map: HashMap<Pos, Option<Vec<Tok>>>,
    resolved: HashMap<Pos, Value>,
    visiting: HashSet<Pos>,
}

/// A cell that is being calculated
struct Frame {
    at: Pos,
    /// The same tokens give the dependencies of the cell now and its value later
    toks: Option<Vec<Tok>>,
    deps: Vec<Pos>,
    next: usize,
    /// The ranges of which INDEX reads one cell: not among `deps`
    index: Vec<usize>,
}

impl<'a> Evaluator<'a> {
    fn run(sheet: &'a Sheet, around: &'a Around<'a>, iter_mode: bool, formulas: Vec<(Pos, Option<Vec<Tok>>)>) -> HashMap<Pos, Value> {
        let order: Vec<Pos> = formulas.iter().map(|(p, _)| *p).collect();
        let waiting: HashSet<Pos> = order.iter().copied().collect();
        let mut e = Evaluator {
            sheet, around, iter_mode,
            extent: sheet.extent(),
            map: formulas.into_iter().collect(),
            resolved: HashMap::new(),
            visiting: HashSet::new(),
        };
        for p in order {
            if !e.resolved.contains_key(&p) {
                e.calculate(p, &waiting);
            }
        }
        e.resolved
    }

    /// Calculates a cell, and before it those that it reads.
    ///
    /// The dependencies are resolved on a stack of frames on the heap, not by
    /// calling this function again: a chain of 100,000 cells that each read
    /// the next one must not use 100,000 levels of the thread's stack.
    fn calculate(&mut self, p: Pos, waiting: &HashSet<Pos>) {
        // The sheet's extent is known: a formula that reads a range of its own sheet must not
        // scan every cell of the sheet to learn it
        let own = WithExtent { sheet: self.sheet, extent: self.extent, ranges: Default::default(), waiting: Some(waiting), unready: Default::default() };
        let mut stack = vec![self.open(p)];
        while let Some(top) = stack.last_mut() {
            if let Some(&d) = top.deps.get(top.next) {
                top.next += 1;
                if self.map.contains_key(&d) && !self.resolved.contains_key(&d) {
                    if self.visiting.contains(&d) {
                        // `d` is being calculated further down the stack: a cycle
                        self.resolved.insert(d, self.cycle_value(d));
                    } else {
                        stack.push(self.open(d));
                    }
                }
                continue;
            }
            let Some(mut f) = stack.pop() else { break };
            own.forget_unready(0);
            let v = self.value(&f, &own);
            if let Some(deps) = self.unready(&f, own.unready.take()) {
                f.deps = deps;
                f.next = 0;
                stack.push(f);
                continue;
            }
            let v = self.settled(&f, v.map(shown));
            self.visiting.remove(&f.at);
            self.resolved.insert(f.at, v);
        }
    }

    fn open(&mut self, at: Pos) -> Frame {
        self.visiting.insert(at);
        let toks = self.map.get_mut(&at).and_then(|t| t.take());
        let index = toks.as_deref().map(index_ranges).unwrap_or_default();
        let deps = toks.as_deref().map(|t| deps_without(t, self.extent, &index)).unwrap_or_default();
        Frame { at, toks, deps, next: 0, index }
    }

    /// The value a cell gets when it is asked for while it is still being
    /// calculated (a cycle). Iterative calculation fills it with the
    /// previous number, starting from 0 as Excel does. Otherwise it is #CIRC!.
    fn cycle_value(&self, p: Pos) -> Value {
        match self.sheet.value(p) {
            _ if !self.iter_mode => Value::Error("#CIRC!".into()),
            Value::Number(n) => Value::Number(n),
            _ => Value::Number(0.0),
        }
    }

    /// The answer of the formula, or None when its text cannot be read
    fn value(&self, f: &Frame, own: &WithExtent) -> Option<Value> {
        let toks = f.toks.as_ref()?;
        let Around { others, at, book_path, date1904, names } = *self.around;
        let mut p = P {
            t: toks, i: 0, sheet: own, resolved: &self.resolved, at: f.at, others, sheet_at: at,
            skip_hidden: Default::default(), skip_nested: Default::default(), lets: Vec::new(), names: Some(names), book_path, date1904,
        };
        p.expr().ok().filter(|_| p.i == toks.len())
    }

    /// Cells read before their formula was calculated: which cells a structured reference,
    /// INDEX, OFFSET or INDIRECT reads is only known here. They are calculated first, and
    /// then this cell again. One that waits for this cell is a circle when INDEX reads it;
    /// of the other references the value it had stands, and the passes go on.
    /// Returns the cells to calculate before `f` is tried again
    fn unready(&mut self, f: &Frame, mut first: Vec<Pos>) -> Option<Vec<Pos>> {
        first.sort_unstable();
        first.dedup();
        first.retain(|d| !self.resolved.contains_key(d));
        let (mut circle, ready): (Vec<Pos>, Vec<Pos>) = first.into_iter().partition(|d| self.visiting.contains(d));
        circle.retain(|d| {
            f.index.iter().any(|k| match f.toks.as_deref().map(|t| &t[*k]) {
                Some(Tok::Range(a, z)) => {
                    (a.row.min(z.row)..=a.row.max(z.row)).contains(&d.row) && (a.col.min(z.col)..=a.col.max(z.col)).contains(&d.col)
                }
                _ => false,
            })
        });
        for d in &circle {
            self.resolved.insert(*d, self.cycle_value(*d));
        }
        (!ready.is_empty() || !circle.is_empty()).then_some(ready)
    }

    /// The answer that the cell gets for the value `v` of its formula
    fn settled(&self, f: &Frame, v: Option<Value>) -> Value {
        let held = self.sheet.value(f.at);
        // A formula that does not read here: the value the cell holds stays
        let Some(v) = v else {
            return if held.is_empty() { Value::Error("#ERROR!".into()) } else { held };
        };
        // The same answer as from the values of the file: the file's value stands
        let same = |k: &crate::FileValue| {
            held == k.file && matches!(&k.ours, Ours::One(o) if *o == v) && f.toks.as_deref().is_some_and(|t| k.shape == shape_of(t))
        };
        if self.sheet.file_values.get(&f.at).is_some_and(same) { held } else { v }
    }
}

/// The answers of a pass on their way into the sheet
struct Pass<'a> {
    around: Around<'a>,
    volatile: HashSet<Pos>,
    changed: bool,
    max_delta: f64,
    /// The cells of the arrays before ([`shadows`])
    freed: HashSet<Pos>,
    spills: BTreeMap<Pos, (u32, u32)>,
    /// The values beside the formulas, and all places that arrays take
    writes: Vec<(Pos, Value)>,
    written: HashSet<Pos>,
}

impl Pass<'_> {
    fn put_answers(&mut self, sheet: &mut Sheet, answers: HashMap<Pos, Value>) {
        for (p, v) in answers {
            let Some(c) = sheet.cells.get_mut(&p).filter(|c| c.formula.is_some()) else { continue };
            // **An empty answer is 0**, as Excel shows for a formula that points to an empty
            // cell. An empty text (`IF(A1="","",…)`) stays one
            let v = shown(v);
            if c.value != v && !self.volatile.contains(&p) {
                self.changed = true;
                self.max_delta = match (&c.value, &v) {
                    (Value::Number(a), Value::Number(b)) => self.max_delta.max((a - b).abs()),
                    // A change that is not one of numbers is still a large one
                    _ => f64::INFINITY,
                };
            }
            c.value = v;
        }
    }

    /// The value of the cell with the array formula itself
    fn put_origin(&mut self, sheet: &mut Sheet, origin: Pos, v: Value) {
        if let Some(c) = sheet.cells.get_mut(&origin) {
            self.changed |= c.value != v && !self.volatile.contains(&origin);
            c.value = v;
        }
    }

    fn put(&mut self, sheet: &mut Sheet, origin: Pos, p: Pos, v: Value) {
        if p == origin {
            self.put_origin(sheet, origin, v);
        } else {
            self.written.insert(p);
            self.writes.push((p, v));
        }
    }

    /// An array formula whose answer spills into the cells beside it
    fn spill(&mut self, sheet: &mut Sheet, origin: Pos, toks: &[Tok]) {
        let rows = match self.around.array(sheet, origin, toks) {
            Ok(rows) => rows,
            Err(e) => return self.put_origin(sheet, origin, e),
        };
        let old = sheet.spills.get(&origin).copied();
        let free = old.is_none_or(|size| cells_of(origin, size).all(|p| p == origin || !self.taken(sheet, p)));
        if free && file_array_stands(sheet, origin, toks, &rows) {
            if let Some(size) = old {
                self.written.extend(cells_of(origin, size));
                self.spills.insert(origin, size);
            }
            return;
        }
        let h = rows.len() as u32;
        let w = rows.iter().map(|r| r.len()).max().unwrap_or(0) as u32;
        // An empty cell that spills is 0, as in Excel
        let answer = |p: Pos| shown(rows[(p.row - origin.row) as usize].get((p.col - origin.col) as usize).cloned().unwrap_or(Value::Empty));
        if h == 0 || w == 0 || h.saturating_mul(w) > 200_000 {
            return self.put_origin(sheet, origin, Value::Error("#NUM!".into()));
        }
        // An answer of 1×1 is an ordinary value (a sum such as =SUM(FILTER(…))+1)
        if (h, w) == (1, 1) {
            return self.put_origin(sheet, origin, answer(origin));
        }
        if cells_of(origin, (h, w)).any(|p| p != origin && self.taken(sheet, p)) {
            return self.put_origin(sheet, origin, Value::Error("#SPILL!".into()));
        }
        for p in cells_of(origin, (h, w)) {
            self.put(sheet, origin, p, answer(p));
        }
        self.spills.insert(origin, (h, w));
    }

    /// Whether a cell has something in it, so that an array may **not** spill into it. What the
    /// arrays of the pass before put there does not count
    fn taken(&self, sheet: &Sheet, p: Pos) -> bool {
        self.written.contains(&p)
            || sheet.cells.get(&p).is_some_and(|c| c.formula.is_some() || (!c.value.is_empty() && !self.freed.contains(&p)))
    }

    /// **An array formula of old (Ctrl+Shift+Enter).** Its range has the size the person gave
    /// it, so it looks for no place and is never #SPILL!. As in Excel, places without an answer are
    /// #N/A and answers without a place are cut
    fn fill(&mut self, sheet: &mut Sheet, origin: Pos, toks: &[Tok], size: (u32, u32)) {
        let rows = match self.around.array(sheet, origin, toks) {
            Ok(rows) => rows,
            Err(e) => return self.put_origin(sheet, origin, e),
        };
        if file_array_stands(sheet, origin, toks, &rows) {
            self.written.extend(cells_of(origin, size));
            return;
        }
        // One row or one column of answers fills every row or column of the range
        let narrow = rows.iter().all(|r| r.len() == 1);
        for p in cells_of(origin, size) {
            let r = if rows.len() == 1 { 0 } else { (p.row - origin.row) as usize };
            let c = if narrow { 0 } else { (p.col - origin.col) as usize };
            let v = rows.get(r).and_then(|row| row.get(c)).cloned().unwrap_or_else(|| Value::Error("#N/A".into()));
            self.put(sheet, origin, p, shown(v));
        }
    }

    /// Empties the places of the arrays before that no array takes now. Their formats stay
    fn clear(&mut self, sheet: &mut Sheet) {
        for p in self.freed.difference(&self.written) {
            let Some(c) = sheet.cells.get_mut(p).filter(|c| c.formula.is_none()) else { continue };
            if !c.value.is_empty() {
                self.changed = true;
                c.value = Value::Empty;
            }
            if c.fmt == Default::default() {
                sheet.cells.remove(p);
            }
        }
    }

    fn write(&mut self, sheet: &mut Sheet) {
        for (p, v) in self.writes.drain(..) {
            match sheet.cells.get_mut(&p) {
                Some(c) => {
                    self.changed |= c.value != v;
                    c.value = v;
                }
                None => {
                    self.changed |= !v.is_empty();
                    sheet.cells.insert(p, Cell { formula: None, value: v, fmt: Default::default() });
                }
            }
        }
    }

    fn put_spills(&mut self, sheet: &mut Sheet) {
        // A one-cell dynamic array read from a file (`t="array"` with `cm`, ECMA-376 18.3.1.40 and
        // the XLDAPR metadata) calculates here as an ordinary formula, so the pass above does not
        // find it. Its mark stays while the cell still holds a formula, or a save would write
        // it as a plain formula (Excel 365 then adds the implicit intersection `@`).
        for (o, size) in &sheet.spills {
            let one = *size == (1, 1) && !self.spills.contains_key(o) && !sheet.cse.contains_key(o);
            if one && sheet.cells.get(o).is_some_and(|c| c.formula.is_some()) {
                self.spills.insert(*o, *size);
            }
        }
        if sheet.spills != self.spills {
            self.changed = true;
            sheet.spills = std::mem::take(&mut self.spills);
        }
        sheet.mark_spills();
    }
}
