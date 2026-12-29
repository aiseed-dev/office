//! The attribute line before a table (`[%header,cols="2,^1"]`): the widths and the alignment of
//! its columns, and whether the table has a header row. The rest of the line (`width`, `frame`,
//! the style of a column ...) is kept as it is written and does not act.

use super::{says_align, MAX_COLS};
use crate::doc::{Align, Table};

/// What is read of the line
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableLine {
    /// The line as it is written
    raw: String,
    /// The widths `cols` gives, as ratios; empty when it gives none (`~` fits the contents)
    pub widths: Vec<f32>,
    /// How the cells of each column stand, one for each column `cols` names; empty without `cols`
    pub align: Vec<Align>,
    /// The `header` option (`Some(true)`), or `noheader`
    pub header: Option<bool>,
    /// Nothing of the line is left unread
    pub whole: bool,
}

/// One attribute of the line: its text between the commas, and its name and value
struct Attr<'a> {
    text: &'a str,
    name: &'a str,
    value: &'a str,
}

/// The attributes between the brackets. A comma in quotes does not part them
fn attrs(line: &str) -> Option<Vec<Attr<'_>>> {
    let inner = line.trim().strip_prefix('[')?.strip_suffix(']')?;
    let mut quoted = false;
    let parts = inner.split(|c: char| {
        quoted ^= c == '"';
        c == ',' && !quoted
    });
    let attr = |text| {
        let text: &str = text;
        let (name, value) = text.split_once('=').unwrap_or(("", text));
        let value = value.trim();
        let bare = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
        Attr { text, name: name.trim(), value: bare }
    };
    Some(parts.map(attr).collect())
}

fn is_options(a: &Attr) -> bool {
    matches!(a.name, "options" | "opts") || a.name.is_empty() && a.value.starts_with('%')
}

fn options<'a>(a: &Attr<'a>) -> impl Iterator<Item = &'a str> {
    a.value.split([',', '%']).map(str::trim).filter(|o| !o.is_empty())
}

/// One entry of `cols`, `[count*][align][width][style]` as Asciidoctor reads it: the count, what
/// stands before the width, the width and the style
fn column(entry: &str) -> Option<(usize, &str, &str, &str)> {
    let (count, rest) = match entry.split_once('*') {
        Some((n, rest)) => (n.trim().parse().ok().filter(|n| (1..=MAX_COLS).contains(n))?, rest),
        None => (1, entry),
    };
    let from = rest.find(|c| !matches!(c, '<' | '^' | '>' | '.')).unwrap_or(rest.len());
    let (align, rest) = rest.split_at(from);
    let to = rest.find(|c: char| !c.is_ascii_digit() && !matches!(c, '%' | '~' | '.')).unwrap_or(rest.len());
    let (width, style) = rest.split_at(to);
    (style.is_empty() || style.len() == 1 && style.starts_with(|c: char| c.is_ascii_lowercase())).then_some((count, align, width, style))
}

fn align_of(marks: &str) -> Align {
    match marks.chars().next().filter(|_| says_align(marks)) {
        Some('^') => Align::Center,
        Some('>') => Align::Right,
        _ => Align::Left,
    }
}

impl TableLine {
    /// The columns of `cols`. `None` when it cannot be read
    fn read_cols(&mut self, cols: &str) -> Option<()> {
        // (`cols="3"` is an old way to write `3*`)
        let old_count = cols.parse::<usize>().ok().filter(|n| *n > 1).map(|n| format!("{n}*"));
        let (mut widths, mut align) = (Vec::new(), Vec::new());
        let (mut fits, mut plain) = (false, true);
        for entry in old_count.as_deref().unwrap_or(cols).split([',', ';']) {
            let (count, marks, width, style) = column(entry.trim())?;
            // (up and down is not read)
            plain &= !marks.contains('.') && style.is_empty();
            let w = match width.trim_end_matches('%') {
                "" => 1.0,
                "~" => {
                    fits = true;
                    1.0
                }
                w => w.parse().ok().filter(|w: &f32| *w > 0.0)?,
            };
            if widths.len() + count > MAX_COLS {
                return None;
            }
            widths.extend(std::iter::repeat_n(w, count));
            align.extend(std::iter::repeat_n(align_of(marks), count));
        }
        self.whole &= plain && !fits;
        self.widths = if fits { Vec::new() } else { widths };
        self.align = align;
        Some(())
    }
}

impl TableLine {
    /// `None` when the line says nothing that is read here
    pub fn read(line: &str) -> Option<TableLine> {
        let mut t = TableLine { raw: line.trim().to_string(), whole: true, ..Default::default() };
        let mut found = false;
        for a in attrs(line)? {
            if a.name == "cols" {
                found = true;
                if t.read_cols(a.value).is_none() {
                    t.whole = false;
                }
            } else if is_options(&a) {
                for o in options(&a) {
                    match o {
                        "header" => t.header = Some(true),
                        "noheader" => t.header = Some(false),
                        _ => t.whole = false,
                    }
                }
            } else {
                t.whole = false;
            }
        }
        (found || t.header.is_some()).then_some(t)
    }

    /// Gives the table what the line says, and the line itself
    pub fn give_to(self, t: &mut Table) {
        t.col_ratio.clone_from(&self.widths);
        t.header_row = self.header.unwrap_or(t.header_row);
        t.adoc_line = Some(self);
    }

    /// The line for a table of `n` columns with these widths and this header row: as it was
    /// written while the table has what the line says, else with that part changed. Empty when
    /// nothing is left
    fn write(&self, now: &[f32], n: usize, header: bool) -> String {
        let same_widths = now == self.widths && (self.align.is_empty() || self.align.len() == n);
        let same_header = self.header.is_none_or(|h| h == header);
        if same_widths && same_header {
            return self.raw.clone();
        }
        let mut out: Vec<String> = Vec::new();
        for a in attrs(&self.raw).unwrap_or_default() {
            if a.name == "cols" && !same_widths {
                if !now.is_empty() {
                    out.push(format!("cols=\"{}\"", changed_cols(a.value, now)));
                }
            } else if is_options(&a) && !same_header {
                let left: Vec<&str> = options(&a).filter(|o| !matches!(*o, "header" | "noheader")).collect();
                match (left.is_empty(), a.name.is_empty()) {
                    (true, _) => {}
                    (false, true) => out.push(left.iter().map(|o| format!("%{o}")).collect()),
                    (false, false) => out.push(format!("{}=\"{}\"", a.name, left.join(","))),
                }
            } else {
                out.push(a.text.trim().to_string());
            }
        }
        if !now.is_empty() && !same_widths && !out.iter().any(|a| a.starts_with("cols=")) {
            out.push(format!("cols=\"{}\"", numbers(now)));
        }
        if out.is_empty() { String::new() } else { format!("[{}]", out.join(",")) }
    }
}

fn number(v: f32) -> String {
    if (v - v.round()).abs() < 0.001 { format!("{}", v.round() as i64) } else { format!("{v}") }
}

/// The value of a `cols` that says only widths
fn numbers(widths: &[f32]) -> String {
    widths.iter().map(|v| number(*v)).collect::<Vec<_>>().join(",")
}

/// The value of `cols` with other widths. While the columns are as many as before each keeps its
/// alignment and style
fn changed_cols(cols: &str, now: &[f32]) -> String {
    let entries: Option<Vec<_>> = cols.split([',', ';']).map(|e| column(e.trim())).collect();
    let each: Vec<(&str, &str)> = entries
        .unwrap_or_default()
        .into_iter()
        .flat_map(|(count, align, _, style)| std::iter::repeat_n((align, style), count))
        .collect();
    if each.len() != now.len() || each.iter().all(|(align, style)| align.is_empty() && style.is_empty()) {
        return numbers(now);
    }
    // (Asciidoctor takes whole numbers only)
    each.iter().zip(now).map(|((align, style), w)| format!("{align}{}{style}", w.round().max(1.0) as i64)).collect::<Vec<_>>().join(",")
}

/// The attribute line to write before `t`, or nothing. With `say_columns` it names the columns in
/// any case: the cells go on over several lines, and a reader cannot count them in the first line
pub(super) fn line_of(t: &Table, say_columns: bool) -> String {
    let n = t.rows.iter().map(|r| r.iter().map(|c| c.span()).sum()).max().unwrap_or(0);
    let named = t.adoc_line.as_ref().is_some_and(|l| l.align.len() == n);
    let even = if say_columns && !named && t.col_ratio.is_empty() { vec![1.0; n] } else { Vec::new() };
    let widths = if even.is_empty() { &t.col_ratio } else { &even };
    match &t.adoc_line {
        Some(line) => line.write(widths, n, t.header_row),
        None if widths.is_empty() => String::new(),
        None => format!("[cols=\"{}\"]", numbers(widths)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> (Vec<f32>, Option<bool>, bool) {
        let t = TableLine::read(line).expect(line);
        (t.widths, t.header, t.whole)
    }

    #[test]
    fn widths_and_the_header_are_read_in_any_order() {
        for line in ["[cols=\"1,5\",options=\"header\"]", "[%header,cols=\"1,5\"]", "[opts=header,cols=\"1,5\"]", "[ %header , cols = \"1, 5\" ]"] {
            assert_eq!(read(line), (vec![1.0, 5.0], Some(true), true), "{line}");
        }
        assert_eq!(read("[%noheader]"), (vec![], Some(false), true));
    }

    #[test]
    fn what_does_not_act_leaves_the_line_partly_read() {
        assert_eq!(read("[cols=\"2,^1,>.^3a\"]"), (vec![2.0, 1.0, 3.0], None, false));
        assert_eq!(read("[cols=\"2*^1,3\"]"), (vec![1.0, 1.0, 3.0], None, true));
        assert_eq!(read("[cols=3*,width=75%]"), (vec![1.0; 3], None, false));
        assert_eq!(read("[cols=\"1.5,3\"]"), (vec![1.5, 3.0], None, true));
        assert_eq!(read("[cols=\"15%;85%\"]"), (vec![15.0, 85.0], None, true));
        assert_eq!(read("[cols=\"~,30%\",%header]"), (vec![], Some(true), false));
        assert_eq!(read("[%header%footer,cols=\"1,1\"]"), (vec![1.0, 1.0], Some(true), false));
    }

    #[test]
    fn the_alignment_of_each_column_is_read() {
        let align = |l: &str| TableLine::read(l).unwrap().align;
        assert_eq!(align("[cols=\"2*^1,>.^3a,.>2,<\"]"), [Align::Center, Align::Center, Align::Right, Align::Left, Align::Left]);
        assert_eq!(align("[cols=\"~,>~\"]"), [Align::Left, Align::Right]);
        assert_eq!(align("[cols=3]").len(), 3);
        assert!(align("[%header]").is_empty());
    }

    #[test]
    fn other_lines_are_not_for_a_table() {
        for line in ["[source,python]", "[quote, name]", "[NOTE]", "[width=\"50%\"]", "text", "[]"] {
            assert_eq!(TableLine::read(line), None, "{line}");
        }
        assert_eq!(TableLine::read("[cols=\"99999999999999999999*\"]").unwrap().align, []);
    }

    #[test]
    fn the_line_is_written_as_it_was_until_the_table_changes() {
        let line = "[ %header, cols=\"2,^1\" ,width=50% ]";
        let t = TableLine::read(line).unwrap();
        assert_eq!(t.write(&t.widths, 2, true), line);
        let t = TableLine::read("[%header%footer,cols=\"2,^1a\",width=50%]").unwrap();
        assert_eq!(t.write(&[30.0, 70.0], 2, true), "[%header%footer,cols=\"30,^70a\",width=50%]");
        assert_eq!(t.write(&[1.0, 2.0, 3.0], 3, true), "[%header%footer,cols=\"1,2,3\",width=50%]");
        assert_eq!(t.write(&[2.0, 1.0], 2, false), "[%footer,cols=\"2,^1a\",width=50%]");
        assert_eq!(t.write(&[], 2, true), "[%header%footer,width=50%]");
        let t = TableLine::read("[options=\"header\"]").unwrap();
        assert_eq!(t.write(&[], 2, false), "");
        assert_eq!(t.write(&[1.0, 3.0], 2, true), "[options=\"header\",cols=\"1,3\"]");
    }
}
