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
        Some(std::array::from_fn(|i| t.pen_of(row, col, i)))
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
            p.border_explicit = true;
        });
    }

    /// The same for the selected cells, or the cell at the caret
    fn border_cell(&mut self, id: &'static str, pt: f32, rgb: Option<[u8; 3]>) {
        let Some(block) = self.table_block() else { return };
        let Some(t) = self.doc.tables().nth(block.table) else { return };
        // The inside lines of a single cell are the table's lines between its rows and columns
        let inside = matches!(id, "between" | "inner" | "innerv");
        let single = block.cells.iter().filter(|c| t.rows[c.0][c.1].v_merge != typeset::VMerge::Continue).count() < 2;
        let cells = if inside && single { t.block_cells(0..t.rows.len(), &(0..t.grid_width())) } else { block.cells };
        let lines: Vec<_> = t
            .block_lines(&cells)
            .into_iter()
            .filter(|&(_, _, side, outer)| match id {
                "top" => outer && side == 0,
                "left" => outer && side == 1,
                "bottom" => outer && side == 2,
                "right" => outer && side == 3,
                "outer" => outer,
                "inner" => !outer,
                "between" => !outer && (side == 0 || side == 2),
                "innerv" => !outer && (side == 1 || side == 3),
                _ => true,
            })
            .collect();
        if lines.is_empty() {
            return;
        }
        // Euro-Office: lines that all have the width and the colour already are taken off
        let off = id == "none" || (id != "all" && lines.iter().all(|&(r, c, side, _)| same(t.pen_of(r, c, side), pt, rgb)));
        let pen = (!off).then(|| self.bd_pen(0.0));
        self.table_edit(move |t| t.put_lines(&lines, pen));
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
