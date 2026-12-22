//! The Borders button and its list (Euro-Office, `onBordersMenu` of Toolbar.js): the sides of a
//! paragraph, or of the cell the caret is in, take the width and the colour chosen in the list.
//! A side that already has that width and colour is taken off instead; the other sides, and the
//! line styles, widths, colours and spaces the file gave them, stay as they are (ECMA-376
//! 17.3.1.24 `w:pBdr`, 17.3.4, 17.4.38 `w:tblBorders`, 17.4.66 `w:tcBorders`).

use crate::*;
use typeset::BorderPen;

/// The widths of the list under "Border Style" (pt), as Euro-Office has them
pub(crate) const BORDER_WIDTHS: [f32; 7] = [0.5, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];

/// The sides a list entry works on, in the order top, left, bottom, right, between
fn sides_of(id: &str) -> &'static [usize] {
    match id {
        "top" => &[0],
        "left" => &[1],
        "bottom" => &[2],
        "right" => &[3],
        "between" => &[4],
        "all" => &[0, 1, 2, 3, 4],
        "outer" => &[0, 1, 2, 3],
        "none" => &[0, 1, 2, 3, 4],
        _ => &[],
    }
}

/// Whether `pen` is a plain line of the width and colour the list holds
fn same(pen: Option<BorderPen>, pt: f32, rgb: Option<[u8; 3]>) -> bool {
    pen.is_some_and(|p| !p.is_none() && p.style_name() == "single" && (p.line_pt() - pt).abs() < 0.01 && p.rgb() == rgb)
}

impl Writer {
    /// The pen the next border is drawn with
    fn bd_pen(&self, space_pt: f32) -> BorderPen {
        BorderPen::plain(self.bd_width, space_pt, self.bd_colour)
    }

    /// The pens of the paragraph at the caret as they are drawn now (a side drawn from the
    /// width of the model, with no pen of its own, is a plain line of that width)
    fn bd_para_pens(p: &typeset::Paragraph) -> [Option<BorderPen>; 5] {
        let b = &p.border;
        std::array::from_fn(|i| {
            if !b.side(i) {
                None
            } else {
                b.pens[i].or_else(|| Some(BorderPen::plain(b.w_pt, b.space_pt, None)))
            }
        })
    }

    /// What each side of the cell at the caret is drawn with: the cell's own pen, else the
    /// table's edge (a side the cell leaves to the table is the table's outer edge on the
    /// outside and the inside line between rows and columns)
    fn bd_cell_pens(&self) -> Option<[Option<BorderPen>; 4]> {
        let (t, row, col) = self.rp_table()?;
        let cell = t.rows.get(row)?.get(col)?;
        let edges = self.rp_cell_edges();
        let tb = t.borders;
        let (rows, cols) = (t.rows.len(), t.rows.iter().map(|r| r.len()).max().unwrap_or(0));
        // The table's edge for side i of a cell in this place: 0 top, 1 left, 2 bottom, 3 right
        let from_table = |i: usize| -> usize {
            match i {
                0 if row == 0 => 0,
                0 => 4,
                1 if col == 0 => 1,
                1 => 5,
                2 if row + 1 == rows => 2,
                2 => 4,
                3 if col + 1 == cols => 3,
                _ => 5,
            }
        };
        Some(std::array::from_fn(|i| match cell.borders.side(i) {
            Some(true) => cell.borders.pens[i].or_else(|| {
                let pt = if cell.borders.pt_of(i) > 0.0 { cell.borders.pt_of(i) } else { 0.5 };
                Some(BorderPen::plain(pt, 0.0, cell.borders.rgb_of(i)))
            }),
            Some(false) => None,
            None => {
                let e = from_table(i);
                edges[i].then(|| tb.pens[e].unwrap_or_else(|| BorderPen::plain(if tb.pt[e] > 0.0 { tb.pt[e] } else { 0.5 }, 0.0, tb.rgb[e])))
            }
        }))
    }

    /// A press on the Borders button or on an entry of its list for the sides it names
    pub(crate) fn border_press(&mut self, id: &str) {
        let id: &'static str = ["top", "left", "bottom", "right", "between", "all", "outer", "none", "inner", "innerv"]
            .into_iter()
            .find(|k| *k == id)
            .unwrap_or("outer");
        self.bd_last = id;
        let (pt, rgb) = (self.bd_width, self.bd_colour);
        if self.cursor_table().is_some() {
            self.border_cell(id, pt, rgb);
            return;
        }
        if matches!(id, "inner" | "innerv") {
            return;
        }
        let Some(p0) = self.rp_para() else { return };
        let now = Self::bd_para_pens(&p0);
        let sides = sides_of(id);
        // Euro-Office: a side that has the width and the colour already is taken off, and so
        // are the four outer sides when they all have them; "none" takes off all; "all" sets all
        let off: Vec<bool> = match id {
            "none" => vec![true; sides.len()],
            "all" => vec![false; sides.len()],
            "outer" => vec![sides.iter().all(|&i| same(now[i], pt, rgb)); sides.len()],
            _ => sides.iter().map(|&i| same(now[i], pt, rgb)).collect(),
        };
        let pen_of = |this: &Self, p: &typeset::Paragraph, i: usize| -> BorderPen {
            // The space to the text stays where the side had one
            this.bd_pen(p.border.pens[i].and_then(|q| q.space).unwrap_or(0) as f32)
        };
        let want: Vec<(usize, bool)> = sides.iter().copied().zip(off).collect();
        // The pens are made before the change, since the closure cannot borrow the writer
        let pens: Vec<BorderPen> = (0..5).map(|i| pen_of(self, &p0, i)).collect();
        self.border_para(move |p| {
            for &(i, off) in &want {
                if off && !p.border.side(i) && p.border.pens[i].is_none() {
                    continue;
                }
                p.border.put_side(i, if off { None } else { Some(pens[i]) });
            }
            p.boxed = p.border.top && p.border.bottom && p.border.left && p.border.right;
            p.border_itta = true;
        });
    }

    /// The same for the cell at the caret. The side a neighbouring cell shares is set as well
    fn border_cell(&mut self, id: &'static str, pt: f32, rgb: Option<[u8; 3]>) {
        // Inside lines belong to the table: its lines between the rows and the columns
        if matches!(id, "between" | "inner" | "innerv") {
            let Some((t, _, _)) = self.rp_table() else { return };
            let tb = t.borders;
            let edges: &[usize] = match id {
                "between" => &[4],
                "inner" => &[4, 5],
                _ => &[5],
            };
            let all_same = edges.iter().all(|&e| tb.on(e) && same(tb.pens[e].or_else(|| Some(BorderPen::plain(if tb.pt[e] > 0.0 { tb.pt[e] } else { 0.5 }, 0.0, tb.rgb[e]))), pt, rgb));
            let pen = self.bd_pen(0.0);
            let edges: Vec<usize> = edges.to_vec();
            self.table_edit(move |t| {
                for &e in &edges {
                    t.borders.set_edge(e, if all_same { None } else { Some(pen) });
                }
            });
            return;
        }
        let Some(now) = self.bd_cell_pens() else { return };
        let sides: &[usize] = match id {
            "top" => &[0],
            "left" => &[1],
            "bottom" => &[2],
            "right" => &[3],
            _ => &[0, 1, 2, 3],
        };
        let off: Vec<bool> = match id {
            "none" => vec![true; sides.len()],
            "all" => vec![false; sides.len()],
            "outer" => vec![sides.iter().all(|&i| same(now[i], pt, rgb)); sides.len()],
            _ => sides.iter().map(|&i| same(now[i], pt, rgb)).collect(),
        };
        let pen = self.bd_pen(0.0);
        let Some((_, row, col)) = self.rp_table().map(|(t, r, c)| (t.rows.len(), r, c)) else { return };
        let want: Vec<(usize, bool)> = sides.iter().copied().zip(off).collect();
        self.table_edit(move |t| {
            for &(i, off) in &want {
                let new = if off { None } else { Some(pen) };
                if let Some(c) = t.rows.get_mut(row).and_then(|r| r.get_mut(col)) {
                    c.borders.put_side(i, new);
                }
                // The neighbour on the other side of the edge says the same, so that the edge
                // does not depend on which of the two cells is asked
                if let Some((nr, nc)) = t.neighbour(row, col, i) {
                    if let Some(c) = t.rows.get_mut(nr).and_then(|r| r.get_mut(nc)) {
                        c.borders.put_side([2, 3, 0, 1][i], new);
                    }
                }
            }
        });
    }

    /// Whether the button shows as pressed: the sides of the kind the button repeats are drawn
    /// at the caret
    pub(crate) fn border_pressed(&self) -> bool {
        let sides: &[usize] = match self.bd_last {
            "none" => return false,
            "all" => &[0, 1, 2, 3],
            "inner" | "innerv" | "between" => return false,
            other => sides_of(other),
        };
        if self.cursor_table().is_some() {
            return self.bd_cell_pens().is_some_and(|p| sides.iter().all(|&i| i < 4 && p[i].is_some()));
        }
        self.rp_para().is_some_and(|p| {
            let n = Self::bd_para_pens(&p);
            sides.iter().all(|&i| n[i].is_some())
        })
    }

    /// The entries of the Borders list (the inside lines work in a table only), then the width
    /// and the colour of the line
    pub(crate) fn border_items(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = vec![
            ("bottom".into(), ui::t!("bd_bottom").to_string()),
            ("top".into(), ui::t!("bd_top").to_string()),
            ("left".into(), ui::t!("bd_left").to_string()),
            ("right".into(), ui::t!("bd_right").to_string()),
            ("none".into(), ui::t!("bd_none").to_string()),
            ("all".into(), ui::t!("bd_all").to_string()),
            ("outer".into(), ui::t!("bd_outer").to_string()),
            ("inner".into(), ui::t!("bd_inside").to_string()),
            ("between".into(), ui::t!("bd_inside_h").to_string()),
            ("innerv".into(), ui::t!("bd_inside_v").to_string()),
        ];
        v.push(("style".into(), ui::t!("bd_style").to_string()));
        v.push(("color".into(), ui::t!("bd_color").to_string()));
        v
    }

    /// The list under "Border Style": the widths, with a mark on the one in use
    pub(crate) fn border_width_items() -> Vec<(String, String)> {
        BORDER_WIDTHS.iter().map(|w| (w.to_string(), format!("{} pt", w))).collect()
    }

    /// The choice of a width in its list
    pub(crate) fn border_set_width(&mut self, key: &str) {
        if let Ok(w) = key.parse::<f32>() {
            self.bd_width = w;
        }
    }

    /// The choice of a colour (`auto` or `RRGGBB`) in its palette
    pub(crate) fn border_set_colour(&mut self, key: &str) {
        self.bd_colour = typeset::hex3(key);
    }

    /// The mark of the list under "Border Style": the width in use
    pub(crate) fn border_width_checked(&self) -> Vec<String> {
        BORDER_WIDTHS.iter().filter(|w| (**w - self.bd_width).abs() < 0.001).map(|w| w.to_string()).collect()
    }
}
