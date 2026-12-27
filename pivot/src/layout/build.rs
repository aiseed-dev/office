//! Makes the cells and the snapshot of a pivot table from its source and its settings.
use super::*;

/// Makes the cells and the snapshot of a pivot table
pub fn build(src: &Source, spec: &Spec) -> Result<Built, String> {
    let agg = check(src, spec)?;
    let mut fields = Fields::new(src, spec);
    let axes = Axes::new(&fields);
    let mut rec = Records::new(&fields, &axes)?;
    if let Some((op, th)) = &spec.vfilter {
        rec.filter(&axes, agg, op, *th)?;
        fields.standard &= matches!(op.as_str(), ">" | ">=" | "<" | "<=" | "=");
    }
    let totals = Totals::new(&axes, &rec, agg)?;
    let tuples = row_order(&totals, axes.rows.len(), &spec.sort);
    let layout = Layout {
        lines: lines(spec, axes.rows.len(), &tuples),
        columns: columns(spec, &axes, &totals),
        caption: match spec.caption.as_str() {
            "" => format!("{} / {}", if spec.agg_label.is_empty() { &spec.agg } else { &spec.agg_label }, spec.value),
            own => own.to_string(),
        },
        src, spec, fields, axes, totals,
    };
    let (mut cells, mut kinds) = layout.head();
    let head_lines = cells.len() as u32;
    // Without data there is nothing for a pivot table of a file to show
    let snap = (layout.fields.standard && !tuples.is_empty()).then(|| layout.snapshot(rec.value_col, head_lines));
    cells.extend(layout.body());
    kinds.extend(layout.lines.iter().map(|l| l.kind));
    Ok(Built { cells, kinds, snap })
}

/// Checks the settings, and gives the function that aggregates
fn check(src: &Source, spec: &Spec) -> Result<&'static str, String> {
    if spec.rows.is_empty() {
        return Err("行に並べる見出しがありません".into());
    }
    if let Some(name) = spec.rows.iter().chain(&spec.cols).chain([&spec.value]).find(|n| !src.head.contains(n)) {
        return Err(format!("「{name}」という見出しが表にありません"));
    }
    let agg = agg_kind(&spec.agg)?;
    if !matches!(spec.show_as.as_str(), "" | "total" | "running_total" | "difference") {
        return Err(format!(
            "計算の種類に「{}」はありません。使えるのは total / running_total / difference",
            spec.show_as
        ));
    }
    Ok(agg)
}

/// The fields of the cache: the columns of the source, and the years that a grouping adds
struct Fields<'a> {
    src: &'a Source,
    spec: &'a Spec,
    /// The number of records
    count: usize,
    list: Vec<Field>,
    /// The fields that stand on an axis for a grouped column
    expanded: HashMap<usize, Vec<usize>>,
    /// Whether the settings can be written as a pivot table of SpreadsheetML
    standard: bool,
}

impl<'a> Fields<'a> {
    fn new(src: &'a Source, spec: &'a Spec) -> Self {
        let count = src.columns.first().map_or(0, |c| c.len());
        let standard = !spec.rows.iter().any(|r| spec.cols.contains(r)) && count > 0;
        let mut f = Fields { src, spec, count, list: Vec::new(), expanded: HashMap::new(), standard };
        for (i, column) in src.columns.iter().enumerate() {
            let (items, index) = distinct(column);
            let name = f.free_name(&src.head[i]);
            let fmt = src.formats.get(i).cloned().flatten();
            f.list.push(Field { cache: CacheField { name, items, fmt, group: None, database: true }, index, group: None });
        }
        for (name, unit) in &spec.group_by {
            let on_axis = spec.rows.contains(name) || spec.cols.contains(name);
            if let Some(i) = f.column(name).filter(|i| on_axis && !f.expanded.contains_key(i)) {
                f.group(i, unit);
            }
        }
        f
    }

    fn column(&self, name: &str) -> Option<usize> {
        self.src.head.iter().position(|h| h == name)
    }

    /// `base`, with a number after it when a field has that name already
    fn free_name(&self, base: &str) -> String {
        let free = |name: &String| !self.list.iter().any(|f| f.cache.name.eq_ignore_ascii_case(name));
        std::iter::once(base.to_string()).chain((2..).map(|k| format!("{base}{k}"))).find(free).expect("a free name")
    }

    /// Groups the column `i`. It keeps its items; a month or quarter grouping adds the years
    fn group(&mut self, i: usize, unit: &str) {
        let (names, date1904) = (&self.spec.names, self.src.date1904);
        // The words that earlier versions wrote for the units
        let unit = match unit {
            "月" => "months",
            "四半期" => "quarters",
            "年" => "years",
            other => other,
        };
        let mut items = self.list[i].cache.items.clone();
        if let Some(width) = unit.strip_prefix("幅:").and_then(|s| s.trim().parse::<f64>().ok()) {
            if width > 0.0 {
                self.standard &= items.iter().all(|v| matches!(v, CacheValue::Number(_) | CacheValue::Missing));
                self.put_group(i, number_groups(&items, width, names), None, &items);
            }
            return;
        }
        // Dates typed as texts are grouped here, but a file cannot group them
        for v in items.iter_mut() {
            if let CacheValue::Text(s) = v {
                if let Some(n) = text_date(s, date1904) {
                    *v = CacheValue::Date(n);
                    self.standard = false;
                }
            }
        }
        if !matches!(unit, "months" | "quarters" | "years") {
            return;
        }
        self.standard &= items.iter().all(|v| matches!(v, CacheValue::Date(_) | CacheValue::Missing));
        let groups = date_groups(&items, unit, names, date1904);
        if unit == "years" {
            return self.put_group(i, groups, None, &items);
        }
        let years = self.list.len();
        self.put_group(i, groups, Some(years as u32), &items);
        let (mut g, of) = date_groups(&items, "years", names, date1904);
        g.base = i as u32;
        self.list.push(Field {
            cache: CacheField { name: self.free_name(&names.years), items: Vec::new(), fmt: None, group: Some(g), database: false },
            index: Vec::new(),
            group: Some(self.list[i].index.iter().map(|&x| of[x as usize]).collect()),
        });
        self.expanded.insert(i, vec![years, i]);
    }

    /// Gives the column `i` the groups `g`; `of` is the group of each of its `items`
    fn put_group(&mut self, i: usize, (mut g, mut of): (CacheGroup, Vec<u32>), par: Option<u32>, items: &[CacheValue]) {
        g.base = i as u32;
        g.par = par;
        // What cannot be grouped stays as a group of its own
        for (k, v) in items.iter().enumerate() {
            let number = matches!(v, CacheValue::Number(_)) && g.by == "range";
            if !number && !matches!(v, CacheValue::Date(_) | CacheValue::Missing) {
                g.items.push(v.value().display());
                of[k] = g.items.len() as u32 - 1;
            }
        }
        let f = &mut self.list[i];
        f.group = Some(f.index.iter().map(|&x| of[x as usize]).collect());
        f.cache.group = Some(g);
        self.expanded.insert(i, vec![i]);
    }

    /// The fields of an axis
    fn expand(&self, names: &[String]) -> Vec<usize> {
        names
            .iter()
            .filter_map(|n| self.column(n))
            .flat_map(|i| self.expanded.get(&i).cloned().unwrap_or_else(|| vec![i]))
            .collect()
    }
}

/// The fields on the axes, and where each record stands on them
struct Axes {
    rows: Vec<usize>,
    cols: Vec<usize>,
    /// The items of every field on an axis or with hidden values, in the order they are shown, and
    /// whether each is hidden
    lists: HashMap<usize, FieldItems>,
    /// The position of each record in the items of each field: first the rows, then the columns
    pos: Vec<Vec<u32>>,
}

impl Axes {
    fn new(fields: &Fields) -> Axes {
        let spec = fields.spec;
        let mut axes = Axes { rows: fields.expand(&spec.rows), cols: fields.expand(&spec.cols), lists: HashMap::new(), pos: Vec::new() };
        let on_axis: Vec<usize> = axes.rows.iter().chain(&axes.cols).copied().collect();
        let hiding = spec.hide.iter().filter(|(_, hidden)| !hidden.is_empty()).filter_map(|(name, _)| fields.column(name));
        for f in on_axis.iter().copied().chain(hiding) {
            if !axes.lists.contains_key(&f) {
                axes.lists.insert(f, axes.items(fields, f));
            }
        }
        axes.pos = on_axis
            .iter()
            .map(|&f| {
                let mut at = vec![0u32; axes.lists[&f].items.len()];
                for (p, (i, _)) in axes.lists[&f].items.iter().enumerate() {
                    at[*i as usize] = p as u32;
                }
                (0..fields.count).map(|r| at[fields.list[f].item_of(r) as usize]).collect()
            })
            .collect();
        axes
    }

    /// The items are listed in the order they are shown, as a program that reads the file
    /// keeps that order
    fn items(&self, fields: &Fields, f: usize) -> FieldItems {
        let (spec, field) = (fields.spec, &fields.list[f]);
        let hidden: HashSet<&str> = spec
            .hide
            .iter()
            .filter(|(name, _)| fields.column(name) == Some(f))
            .flat_map(|(_, v)| v.iter().map(String::as_str))
            .collect();
        let hides = |i: u32| {
            !hidden.is_empty() && field.names_of(i, &spec.names, fields.src.date1904).iter().any(|t| hidden.contains(t.as_str()))
        };
        let mut order = field.shown_order();
        if spec.sort == "labels_z_2" && self.rows.contains(&f) {
            order.reverse();
        }
        FieldItems { field: f as u32, items: order.into_iter().map(|i| (i, hides(i))).collect() }
    }

    /// Whether no item of record `r` is hidden
    fn shows(&self, r: usize) -> bool {
        self.rows.iter().chain(&self.cols).zip(&self.pos).all(|(f, pos)| !self.lists[f].items[pos[r] as usize].1)
    }

    /// The positions in the first `l` row fields, with or without the column fields
    fn keys(&self, l: usize, across: bool) -> Vec<&[u32]> {
        let cols = if across { &self.pos[self.rows.len()..] } else { &[] };
        self.pos[..l].iter().chain(cols).map(|v| v.as_slice()).collect()
    }
}

/// The values that are aggregated
struct Records<'a> {
    value_col: usize,
    column: &'a [CacheValue],
    values: Vec<Option<f64>>,
    filled: Vec<u32>,
    /// The records that no filter takes out
    kept: Vec<usize>,
}

impl<'a> Records<'a> {
    fn new(fields: &Fields<'a>, axes: &Axes) -> Result<Self, String> {
        let value_col = fields.column(&fields.spec.value).ok_or("no value column")?;
        let column = &fields.src.columns[value_col];
        Ok(Records {
            value_col,
            column,
            values: column.iter().map(number).collect(),
            filled: column.iter().map(|v| !matches!(v, CacheValue::Missing) as u32).collect(),
            kept: (0..fields.count).filter(|&r| axes.shows(r)).collect(),
        })
    }

    fn gather(&self, keys: &[&[u32]]) -> Result<HashMap<Vec<u32>, Sums>, String> {
        gather(keys, &self.values, &self.filled, &self.kept)
    }

    /// The value filter keeps the items of the innermost row field whose value meets the condition
    fn filter(&mut self, axes: &Axes, agg: &'static str, op: &str, th: f64) -> Result<(), String> {
        let n = axes.rows.len();
        let keys = axes.keys(n, false);
        let each = self.gather(&keys)?;
        let t = Totals { agg, maps: HashMap::from([((n, false), each)]), errors: HashMap::new() };
        self.kept.retain(|&r| matches!(t.value(n, false, &key_of(&keys, r)), Some(Value::Number(v)) if compare(v, op, th)));
        Ok(())
    }
}

fn key_of(keys: &[&[u32]], r: usize) -> Vec<u32> {
    keys.iter().map(|k| k[r]).collect()
}

impl Totals {
    fn new(axes: &Axes, rec: &Records, agg: &'static str) -> Result<Totals, String> {
        let mut totals = Totals { agg, maps: HashMap::new(), errors: HashMap::new() };
        for l in 0..=axes.rows.len() {
            for across in [false, true] {
                if across && axes.cols.is_empty() {
                    continue;
                }
                let keys = axes.keys(l, across);
                totals.maps.insert((l, across), rec.gather(&keys)?);
                let mut errors = HashMap::new();
                for &r in &rec.kept {
                    if let CacheValue::Error(e) = &rec.column[r] {
                        errors.entry(key_of(&keys, r)).or_insert_with(|| e.clone());
                    }
                }
                totals.errors.insert((l, across), errors);
            }
        }
        Ok(totals)
    }
}

/// The row items in the order of `sort`: by label, or by the value of each level
fn row_order(totals: &Totals, n: usize, sort: &str) -> Vec<Vec<u32>> {
    let value = |key: &[u32]| match totals.value(key.len(), false, key) {
        Some(Value::Number(v)) => v,
        _ => f64::NEG_INFINITY,
    };
    let mut tuples: Vec<Vec<u32>> = totals.maps[&(n, false)].keys().cloned().collect();
    tuples.sort_by(|a, b| {
        // The first level where the two differ decides
        let Some(l) = (0..n).find(|&l| a[l] != b[l]) else { return std::cmp::Ordering::Equal };
        let by_value = || value(&a[..=l]).total_cmp(&value(&b[..=l]));
        match sort {
            "largest_value_first" => by_value().reverse(),
            "smallest_value_first" => by_value(),
            _ => std::cmp::Ordering::Equal,
        }
        .then(a[l].cmp(&b[l]))
    });
    tuples
}

/// The lines of the data area
fn lines(spec: &Spec, n: usize, tuples: &[Vec<u32>]) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for (i, key) in tuples.iter().enumerate() {
        let same = i.checked_sub(1).map_or(0, |b| (0..n - 1).take_while(|&l| tuples[b][l] == key[l]).count());
        lines.push(Line { kind: KIND_DATA, key: key.clone(), same });
        if n >= 2 && tuples.get(i + 1).is_none_or(|next| next[0] != key[0]) {
            for (kind, wanted) in [(KIND_SUB, spec.subtotals), (KIND_BLANK, spec.blank_rows)] {
                if wanted {
                    lines.push(Line { kind, key: vec![key[0]], same: 0 });
                }
            }
        }
    }
    if spec.totals && !tuples.is_empty() {
        lines.push(Line { kind: KIND_TOTAL, key: Vec::new(), same: 0 });
    }
    lines
}

/// The columns of the data area: the positions of the column items, None for the grand total
fn columns(spec: &Spec, axes: &Axes, totals: &Totals) -> Vec<Option<Vec<u32>>> {
    if axes.cols.is_empty() {
        return vec![None];
    }
    let mut columns: Vec<Option<Vec<u32>>> = totals.maps[&(0, true)].keys().cloned().map(Some).collect();
    columns.sort();
    if spec.totals && !columns.is_empty() {
        columns.push(None);
    }
    columns
}

/// The parts of the pivot table, from which its cells and its snapshot are written
struct Layout<'a> {
    src: &'a Source,
    spec: &'a Spec,
    fields: Fields<'a>,
    axes: Axes,
    totals: Totals,
    lines: Vec<Line>,
    columns: Vec<Option<Vec<u32>>>,
    caption: String,
}

impl Layout<'_> {
    fn width(&self) -> usize {
        let (n, m) = (self.axes.rows.len(), self.axes.cols.len());
        if m == 0 { n + 1 } else { (n + self.columns.len()).max(n + m) }
    }

    fn item(&self, f: usize, p: u32) -> PCell {
        self.fields.list[f].label(self.axes.lists[&f].items[p as usize].0, &self.spec.names)
    }

    fn field_name(&self, f: usize) -> PCell {
        PCell::text(self.fields.list[f].cache.name.clone())
    }

    /// The lines above the data
    fn head(&self) -> (Vec<Vec<PCell>>, Vec<char>) {
        let (n, m) = (self.axes.rows.len(), self.axes.cols.len());
        let empty = || vec![PCell::default(); self.width()];
        let mut names = empty();
        for (l, &f) in self.axes.rows.iter().enumerate() {
            names[l] = self.field_name(f);
        }
        if m == 0 {
            names[n] = PCell::text(self.caption.clone());
            return (vec![names], vec![KIND_HEAD]);
        }
        let mut top = empty();
        top[0] = PCell::text(self.caption.clone());
        for (l, &f) in self.axes.cols.iter().enumerate() {
            top[n + l] = self.field_name(f);
        }
        let (mut cells, mut kinds) = (vec![top], vec![KIND_LABEL]);
        for (l, &f) in self.axes.cols.iter().enumerate() {
            let mut row = if l + 1 == m { std::mem::take(&mut names) } else { empty() };
            let mut before: Option<&Vec<u32>> = None;
            for (j, col) in self.columns.iter().enumerate() {
                match col {
                    Some(key) => {
                        if before.is_none_or(|p| p[..=l] != key[..=l]) {
                            row[n + j] = self.item(f, key[l]);
                        }
                        before = Some(key);
                    }
                    None if l == 0 => row[n + j] = PCell::text(self.spec.grand_label.clone()),
                    None => {}
                }
            }
            cells.push(row);
            kinds.push(KIND_HEAD);
        }
        (cells, kinds)
    }

    /// The lines of the data, with their labels
    fn body(&self) -> Vec<Vec<PCell>> {
        let n = self.axes.rows.len();
        let mut rows: Vec<Vec<PCell>> = self.lines.iter().map(|line| self.labels(line)).collect();
        for (j, col) in self.columns.iter().enumerate() {
            for (row, cell) in rows.iter_mut().zip(self.values(col)) {
                row[n + j] = cell;
            }
        }
        rows
    }

    fn labels(&self, line: &Line) -> Vec<PCell> {
        let (spec, rows) = (self.spec, &self.axes.rows);
        let mut row = vec![PCell::default(); self.width()];
        match line.kind {
            KIND_DATA => {
                for l in if spec.compact { line.same } else { 0 }..rows.len() {
                    row[l] = self.item(rows[l], line.key[l]);
                }
            }
            KIND_SUB => {
                let label = self.item(rows[0], line.key[0]).show(self.src.date1904);
                row[0] = PCell::text(spec.subtotal_label.replace("{}", &label));
            }
            KIND_TOTAL => row[0] = PCell::text(spec.grand_label.clone()),
            _ => {}
        }
        row
    }

    /// The aggregated value of a line in a column
    fn value(&self, line: &Line, col: &Option<Vec<u32>>) -> Option<Value> {
        let key: Vec<u32> = line.key.iter().chain(col.iter().flatten()).copied().collect();
        self.totals.value(line.key.len(), col.is_some(), &key)
    }

    /// The cells of one column, as the settings show them
    fn values(&self, col: &Option<Vec<u32>>) -> Vec<PCell> {
        let plain = |value: Value| PCell { value, fmt: None };
        match self.spec.show_as.as_str() {
            "total" => {
                let grand = match self.totals.value(0, false, &[]) {
                    Some(Value::Number(v)) => v,
                    _ => 0.0,
                };
                let shown = |line| share(self.value(line, col), grand);
                self.lines.iter().map(|l| if l.kind == KIND_BLANK { PCell::default() } else { shown(l) }).collect()
            }
            "running_total" => self.along(col, |before, now| {
                let sum = before.unwrap_or(0.0) + now.unwrap_or(0.0);
                (Some(sum), Value::Number(sum))
            }),
            "difference" => self.along(col, |before, now| {
                let d = now.zip(before).map_or(Value::Empty, |(v, p)| Value::Number(v - p));
                (now, d)
            }),
            _ => self.lines.iter().map(|l| if l.kind == KIND_BLANK { PCell::default() } else { plain(self.value(l, col).unwrap_or_default()) }).collect(),
        }
    }

    /// The running total and the difference go along the innermost row field: `step` gets what it
    /// kept of the line before and the value of this line
    fn along(&self, col: &Option<Vec<u32>>, step: impl Fn(Option<f64>, Option<f64>) -> (Option<f64>, Value)) -> Vec<PCell> {
        let inner = self.axes.rows.len() - 1;
        let mut parent: Option<&[u32]> = None;
        let mut kept = None;
        let mut cells = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            if line.kind != KIND_DATA {
                cells.push(PCell::default());
                continue;
            }
            if parent != Some(&line.key[..inner]) {
                parent = Some(&line.key[..inner]);
                kept = None;
            }
            // Records with blank values count as nothing
            let now = match self.value(line, col) {
                Some(Value::Number(v)) => Some(v),
                Some(Value::Empty) => Some(0.0),
                _ => None,
            };
            let (keep, value) = step(kept, now);
            kept = keep;
            cells.push(PCell { value, fmt: None });
        }
        cells
    }

    fn snapshot(&self, value_col: usize, head_lines: u32) -> Snapshot {
        let (axes, list) = (&self.axes, &self.fields.list);
        let database = list.iter().filter(|f| f.cache.database).count();
        let mut items: Vec<FieldItems> = axes.lists.values().cloned().collect();
        items.sort_by_key(|l| l.field);
        Snapshot {
            records: (0..self.fields.count).map(|r| list[..database].iter().map(|f| f.index[r]).collect()).collect(),
            rows: axes.rows.iter().map(|&f| f as u32).collect(),
            cols: axes.cols.iter().map(|&f| f as u32).collect(),
            value: value_col as u32,
            caption: self.caption.clone(),
            grand_label: self.spec.grand_label.clone(),
            items,
            row_items: self.row_items(),
            col_items: self.col_items(),
            first_data_row: head_lines,
            first_data_col: axes.rows.len() as u32,
            date1904: self.src.date1904,
            settings: Default::default(),
            fields: list.iter().map(|f| f.cache.clone()).collect(),
        }
    }

    /// `rowItems` (18.10.1.84)
    fn row_items(&self) -> Vec<LayoutItem> {
        let item = |line: &Line| match line.kind {
            KIND_DATA => LayoutItem { t: 'd', r: line.same as u32, x: line.key[line.same..].to_vec() },
            KIND_SUB => LayoutItem { t: 's', r: 0, x: vec![line.key[0]] },
            KIND_BLANK => LayoutItem { t: 'b', r: 0, x: vec![line.key[0]] },
            _ => LayoutItem { t: 'g', r: 0, x: vec![0] },
        };
        self.lines.iter().map(item).collect()
    }

    /// `colItems` (18.10.1.15)
    fn col_items(&self) -> Vec<LayoutItem> {
        let m = self.axes.cols.len();
        let mut before: Option<&Vec<u32>> = None;
        let mut items = Vec::new();
        for col in &self.columns {
            items.push(match col {
                Some(key) => {
                    let same = before.map_or(0, |p| (0..m - 1).take_while(|&l| p[l] == key[l]).count());
                    before = Some(key);
                    LayoutItem { t: 'd', r: same as u32, x: key[same..].to_vec() }
                }
                None if m == 0 => LayoutItem { t: 'd', r: 0, x: Vec::new() },
                None => LayoutItem { t: 'g', r: 0, x: vec![0] },
            });
        }
        items
    }
}

/// A value as a percentage of the grand total
fn share(v: Option<Value>, grand: f64) -> PCell {
    let of = |v: f64| PCell { value: Value::Number(v / grand), fmt: Some(PERCENT.into()) };
    match v {
        // An empty sum counts as nothing
        Some(Value::Empty) if grand != 0.0 => PCell { value: Value::Number(0.0), fmt: Some(PERCENT.into()) },
        Some(Value::Number(v)) if grand != 0.0 => of(v),
        Some(Value::Number(_)) => PCell { value: Value::Error("#DIV/0!".into()), fmt: None },
        Some(e) => PCell { value: e, fmt: None },
        None => PCell::default(),
    }
}
