//! Writing a table (`w:tbl`): its properties, its grid, its rows and its cells.

use super::*;
use quick_xml::events::{BytesEnd, BytesStart as BS};

type Out = Writer<Cursor<Vec<u8>>>;

pub(super) fn write_table(w: &mut Out, t: &typeset::Table,
        imgn: &mut usize, media: &mut Vec<std::sync::Arc<Vec<u8>>>,
        cmts: &mut Vec<Comment>, bmn: &mut BmIds,
        trkn: &mut usize, author: &str, base: f32) {
    // A table kept in another file has no rows until a caller fills it with the rows that the
    // screen shows (`typeset::fill_external_tables`); those are written as an ordinary table.
    // One that is not filled is left out, since a `w:tbl` without `w:tr` is not valid.
    if t.external.is_some() && t.rows.is_empty() {
        return;
    }
    // The shares of an AsciiDoc table (`[cols="1,3"]`) become the widths of `w:tblGrid`. A table
    // that says nothing of its columns has equal ones over the whole width, as on the screen; a
    // `w:gridCol` without a width would make each as wide as its text (17.4.16)
    if wants_widths(t) {
        let mut t = t.clone();
        equal_shares(&mut t);
        let width = t.width_mm.unwrap_or(TEXT_WIDTH_MM.get());
        typeset::theme::widths_from_ratio(&mut t, width);
        write_table(w, &t, imgn, media, cmts, bmn, trkn, author, base);
        return;
    }
    // **The title of the table** (`.題` of AsciiDoc) goes in as a paragraph just before the table,
    // as a block title is written. A table has no title element that is printed:
    // `w:tblCaption` (ECMA-376 17.4.40) only names the table, and Word keeps it as the alternative
    // text of the table (it is not drawn), as the reader here takes it (`Table::alt_title`)
    if let Some(title) = t.title.as_deref().filter(|s| !s.trim().is_empty()) {
        write_para(w, &typeset::Paragraph::for_table_title(title), imgn, media, cmts, bmn, trkn, author, base);
    }
    marks(w, bmn, t, typeset::TableAt::Before);
    // A table that was not edited is written as it was read ([`typeset::verbatim`])
    if let Some(raw) = verbatim_pkg().and_then(|pkg| verbatim_ok(t.verbatim(pkg))) {
        let _ = w.get_mut().write_all(raw.as_bytes());
        marks(w, bmn, t, typeset::TableAt::After);
        return;
    }
    w.write_event(Event::Start(BS::new("w:tbl"))).unwrap();
    table_props(w, t);
    grid(w, t);
    // The controls of whole rows that are open (`Cellbox::sdt`); the ends count only the starts
    // that are open, since a deleted row took its control's start or end with it
    let mut rows_open = 0usize;
    for (ri, row) in t.rows.iter().enumerate() {
        marks(w, bmn, t, typeset::TableAt::Row(ri));
        for r in row.iter().flat_map(|c| &c.sdt.open).filter(|r| r.holds == 2) {
            write_sdt_start(w, r);
            rows_open += 1;
        }
        w.write_event(Event::Start(BS::new("w:tr"))).unwrap();
        let mut cells_open = 0usize;
        exceptions(w, t, ri);
        let (pad_before, pad_after) = (pad_at_start(row), pad_at_end(row));
        row_props(w, t, ri, pad_before, pad_after);
        // 格子の何列目かは、前のセルが呑んだ分も数えます
        let mut ci = 0usize;
        // How many cells are written as `w:tc` so far (for the marks between cells)
        let mut written = 0usize;
        for (cx, cell) in row.iter().enumerate() {
            if (cx == 0 && pad_before.is_some()) || (cx + 1 == row.len() && pad_after.is_some()) {
                ci += cell.span();
                continue;
            }
            marks(w, bmn, t, typeset::TableAt::Cell(ri, written));
            written += 1;
            for r in cell.sdt.open.iter().filter(|r| r.holds == 1) {
                write_sdt_start(w, r);
                cells_open += 1;
            }
            w.write_event(Event::Start(BS::new("w:tc"))).unwrap();
            cell_props(w, t, cell, (ri, written - 1), ci);
            cell_content(w, cell, imgn, media, cmts, bmn, trkn, author, base);
            w.write_event(Event::End(BytesEnd::new("w:tc"))).unwrap();
            let n = (cell.sdt.close as usize).min(cells_open);
            for _ in 0..n {
                let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
            }
            cells_open -= n;
            ci += cell.span();
        }
        marks(w, bmn, t, typeset::TableAt::Cell(ri, written));
        for _ in 0..cells_open {
            let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
        }
        w.write_event(Event::End(BytesEnd::new("w:tr"))).unwrap();
        let n = (row.iter().map(|c| c.sdt.close_row as usize).sum::<usize>()).min(rows_open);
        for _ in 0..n {
            let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
        }
        rows_open -= n;
    }
    for _ in 0..rows_open {
        let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
    }
    marks(w, bmn, t, typeset::TableAt::Row(t.rows.len()));
    w.write_event(Event::End(BytesEnd::new("w:tbl"))).unwrap();
    marks(w, bmn, t, typeset::TableAt::After);
}

/// The bookmark marks of the table at one place
fn marks(w: &mut Out, bmn: &mut BmIds, t: &typeset::Table, at: typeset::TableAt) {
    bmn.write_all(w, t.marks.iter().filter(|m| m.at == at).map(|m| &m.mark));
}

/// `w:tblPr`: the properties of the table, in the order of CT_TblPr
fn table_props(w: &mut Out, t: &typeset::Table) {
    w.write_event(Event::Start(BS::new("w:tblPr"))).unwrap();
    place(w, t);
    width_and_indent(w, t);
    borders(w, t);
    // The table's own shading (`w:shd`, 17.4.33), between `w:tblBorders` and `w:tblLayout`
    if let Some(x) = &t.shd_raw {
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    // 列幅の固定。既定(autofit)は書かない — docx の既定と同じ
    if t.fixed_layout {
        let mut e = BS::new("w:tblLayout");
        e.push_attribute(("w:type", "fixed"));
        w.write_event(Event::Empty(e)).unwrap();
    }
    margins(w, t);
    look(w, t);
    // The caption and the description for readers that speak (`w:tblCaption`
    // 17.4.40, `w:tblDescription` 17.4.46), last in CT_TblPrBase
    for (tag, v) in [("w:tblCaption", &t.alt_title), ("w:tblDescription", &t.alt_descr)] {
        if let Some(v) = v {
            let mut e = BS::new(tag);
            e.push_attribute(("w:val", v.as_str()));
            w.write_event(Event::Empty(e)).unwrap();
        }
    }
    // The properties before the change (`w:tblPrChange`, 17.13.5.34), last in CT_TblPr
    for r in t.revs_at(typeset::TableRevAt::Table) {
        let x = crate::revision::element_xml(r, crate::revision::next_id());
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    w.write_event(Event::End(BytesEnd::new("w:tblPr"))).unwrap();
}

/// The style of the table, its place when it floats, and its direction
fn place(w: &mut Out, t: &typeset::Table) {
    // スタイル名(読んだ名前を返すだけ — 定義は styles.xml の持ち物)。
    // スキーマ(CT_TblPr)の並び: tblStyle → jc → tblBorders → tblLayout
    if let Some(st) = &t.style {
        let mut e = BS::new("w:tblStyle");
        e.push_attribute(("w:val", st.as_str()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // **A floating table** (`w:tblpPr`, ECMA-376 17.4.57) and whether other
    // floating tables may overlap it (`w:tblOverlap`, 17.4.56), next after the
    // style in CT_TblPrBase. The attributes are written as the file stated
    // them; 14 tables of 8 files lost them on saving, and with them the
    // position of the table and the text that flows around it (2026-10-21).
    // An omitted `w:tblOverlap` means "overlap", so only `never` is written
    if let Some(fp) = &t.float_pos {
        let mut e = BS::new("w:tblpPr");
        for (name, v) in [
            ("w:leftFromText", fp.left_from_text), ("w:rightFromText", fp.right_from_text),
            ("w:topFromText", fp.top_from_text), ("w:bottomFromText", fp.bottom_from_text),
        ] {
            if let Some(v) = v {
                e.push_attribute((name, v.to_string().as_str()));
            }
        }
        for (name, v) in [("w:vertAnchor", &fp.vert_anchor), ("w:horzAnchor", &fp.horz_anchor),
                          ("w:tblpXSpec", &fp.x_spec)] {
            if let Some(v) = v {
                e.push_attribute((name, v.as_str()));
            }
        }
        if let Some(v) = fp.x {
            e.push_attribute(("w:tblpX", v.to_string().as_str()));
        }
        if let Some(v) = &fp.y_spec {
            e.push_attribute(("w:tblpYSpec", v.as_str()));
        }
        if let Some(v) = fp.y {
            e.push_attribute(("w:tblpY", v.to_string().as_str()));
        }
        w.write_event(Event::Empty(e)).unwrap();
        if fp.no_overlap {
            let mut o = BS::new("w:tblOverlap");
            o.push_attribute(("w:val", "never"));
            w.write_event(Event::Empty(o)).unwrap();
        }
    }
    // **A table that runs from right to left** (`w:bidiVisual`, ECMA-376
    // 17.4.1), after `w:tblOverlap` and before `w:tblW` in CT_TblPrBase
    if t.bidi_visual {
        w.write_event(Event::Empty(BS::new("w:bidiVisual"))).unwrap();
    }
}

/// The preferred width, the alignment and the indent of the table
fn width_and_indent(w: &mut Out, t: &typeset::Table) {
    // **The preferred width** (`w:tblW`, 17.4.63). The model holds a
    // percentage (1/50 % in the file) and a width in twips as numbers the
    // layout uses, so they are written from those; a width of another kind
    // (`auto`, `nil`, or 0) is written as the file stated it. 82 of 216
    // documents lost this on saving (2026-10-21)
    let tbl_w: Option<(&str, i64)> = if let Some(pct) = t.width_pct {
        Some(("pct", (pct * 50.0).round() as i64))
    } else if let Some(mm) = t.width_mm {
        Some(("dxa", (mm * 1440.0 / 25.4).round() as i64))
    } else {
        t.width_stated.map(|sw| (sw.type_name(), sw.w as i64))
    };
    if let Some((kind, v)) = tbl_w {
        let mut e = BS::new("w:tblW");
        e.push_attribute(("w:w", v.to_string().as_str()));
        e.push_attribute(("w:type", kind));
        w.write_event(Event::Empty(e)).unwrap();
    }
    if let Some(a) = t.align {
        let mut e = BS::new("w:jc");
        e.push_attribute(("w:val", a.as_docx()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // **表の左のインデント**(`w:tblInd`)。読むときにセルの左余白を
    // 引いてあるので、返すときは足し直します(古い測り方に戻す)
    // A `w:tblInd` that the reader took the cell margin off and left nothing (the text
    // started at the margin, the border 108 twips outside it) is written back too
    // (and one the file stated as 0, which puts away the indent of the table's style); a table
    // that stated none is saved without one while the indent is what it was read as
    if t.indent_mm.abs() > 0.01 || t.indent_shift_mm.is_some_and(|v| v.abs() > 0.01) || t.ind_stated {
        // What a reader of this file takes off ([`write_body_table`])
        let left_cell = t.indent_shift_mm.unwrap_or(0.0);
        let tw = ((t.indent_mm + left_cell) * 1440.0 / 25.4).round() as i64;
        if tw != 0 || t.ind_stated {
            let mut e = BS::new("w:tblInd");
            let tw = tw.to_string();
            e.push_attribute(("w:w", tw.as_str()));
            e.push_attribute(("w:type", "dxa"));
            w.write_event(Event::Empty(e)).unwrap();
        }
    }
}

/// `w:tblBorders`, when the table has borders of its own
fn borders(w: &mut Out, t: &typeset::Table) {
    // **読んだ辺をそのまま返します**(2026-08-30)。前は必ず
    // 6辺とも書いていたので、下線だけの様式を開いて保存すると
    // 枠だらけになりました
    let bd = t.borders;
    // A table that said nothing of its own about borders and still has the
    // borders it got from its table style gets no `w:tblBorders`: a direct
    // table property is applied after the style (ECMA-376 17.7.2, style
    // hierarchy; 17.4.38 tblBorders is such a property), so writing the
    // style's values back would change how the style's conditional
    // formatting (first row, banding) shows in Word. An edited border, or a
    // table of our own, is written.
    let from_style = t.style_borders_unset && t.read_borders == Some(bd);
    if from_style {
        return;
    }
    w.write_event(Event::Start(BS::new("w:tblBorders"))).unwrap();
    for (i, (side, draw)) in [
        ("top", bd.top), ("left", bd.left), ("bottom", bd.bottom),
        ("right", bd.right), ("insideH", bd.inside_h), ("insideV", bd.inside_v),
    ].into_iter().enumerate() {
        // An edge the file left to the table style, and nobody has changed since
        if t.style_edges & (1 << i) != 0 && t.read_borders.is_some_and(|r| {
            [r.top, r.left, r.bottom, r.right, r.inside_h, r.inside_v][i] == draw
                && r.pt[i] == bd.pt[i]
                && r.rgb[i] == bd.rgb[i]
        }) {
            continue;
        }
        let tag = format!("w:{side}");
        let mut e = BS::new(tag.as_str());
        // The pen the file stated, while the edge is as it says (ECMA-376 17.4.38, 17.18.2)
        if let Some(pen) = bd.pen_to_write(i) {
            for (k, v) in pen.attrs() {
                e.push_attribute((k, v.as_str()));
            }
            w.write_event(Event::Empty(e)).unwrap();
            continue;
        }
        if draw {
            // The width and colour read, else 0.5pt black
            let sz = if bd.pt[i] > 0.0 { (bd.pt[i] * 8.0).round() as i64 } else { 4 };
            let colour = bd.rgb[i].map(|c| format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]));
            e.push_attribute(("w:val", "single"));
            e.push_attribute(("w:sz", sz.to_string().as_str()));
            e.push_attribute(("w:color", colour.as_deref().unwrap_or("000000")));
        } else {
            // **「引かない」と明に言います。** 黙って書かないと、
            // 表のスタイルの罫線が出てきます
            e.push_attribute(("w:val", "nil"));
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    w.write_event(Event::End(BytesEnd::new("w:tblBorders"))).unwrap();
}

/// `w:tblCellMar`: the margins of the cells of the table
fn margins(w: &mut Out, t: &typeset::Table) {
    // **表のセルの余白**(`w:tblCellMar`)
    if let Some(m) = t.cell_mar_mm {
        w.write_event(Event::Start(BS::new("w:tblCellMar"))).unwrap();
        // Only the sides the file named, when it is known which they were
        let sides = if t.cell_mar_sides == 0 { 0x0F } else { t.cell_mar_sides };
        for (bit, the_name, mm) in [(0, "top", m[0]), (3, "left", m[3]), (2, "bottom", m[2]), (1, "right", m[1])] {
            // (a side the app has set since is no 0 any more, and is written)
            if sides & (1 << bit) == 0 && mm.abs() < 0.001 {
                continue;
            }
            let tag = format!("w:{the_name}");
            let mut e = BS::new(tag.as_str());
            let tw = ((mm * 1440.0 / 25.4).round() as i64).max(0).to_string();
            e.push_attribute(("w:w", tw.as_str()));
            e.push_attribute(("w:type", "dxa"));
            w.write_event(Event::Empty(e)).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("w:tblCellMar"))).unwrap();
    }
}

/// `w:tblLook`: which conditions of the table style apply
fn look(w: &mut Out, t: &typeset::Table) {
    // **Which conditions of the table style apply** (`w:tblLook`, ECMA-376
    // 17.4.55; `w:val` is the bitmask of Part 4 14.4.11). After
    // `w:tblCellMar` in the order of CT_TblPrBase. It was never written, so a
    // saved table lost its header row, first column and banding settings, and
    // the rules and fills the style draws for them (2026-10-21: 6 of the 38
    // documents whose ruled lines were missing after saving). A table with no
    // condition on is the default of the element, so nothing is written.
    let lk = t.look;
    if lk.first_row || lk.last_row || lk.first_col || lk.last_col || lk.no_h_band || lk.no_v_band {
        let bits = [
            (lk.first_row, 0x0020u32), (lk.last_row, 0x0040), (lk.first_col, 0x0080),
            (lk.last_col, 0x0100), (lk.no_h_band, 0x0200), (lk.no_v_band, 0x0400),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .fold(0, |a, (_, b)| a | b);
        let mut e = BS::new("w:tblLook");
        e.push_attribute(("w:val", format!("{bits:04X}").as_str()));
        for (name, on) in [
            ("w:firstRow", lk.first_row), ("w:lastRow", lk.last_row),
            ("w:firstColumn", lk.first_col), ("w:lastColumn", lk.last_col),
            ("w:noHBand", lk.no_h_band), ("w:noVBand", lk.no_v_band),
        ] {
            e.push_attribute((name, if on { "1" } else { "0" }));
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
}

/// `w:tblGrid`: the widths of the columns
fn grid(w: &mut Out, t: &typeset::Table) {
    // 列幅を返す(読んだものを捨てると、保存で表の形が変わる)。
    // tblGrid は ECMA-376 の必須部品 — 幅の指定が無い(等分)表でも
    // **幅なしの gridCol を格子の列数ぶん書く**。省くと python-docx が
    // 表を読めない(2026-08-12 の突き合わせで発覚)
    w.write_event(Event::Start(BS::new("w:tblGrid"))).unwrap();
    if t.col_mm.is_empty() {
        let cols = t
            .rows
            .iter()
            .map(|r| r.iter().map(|c| c.span()).sum::<usize>())
            .max()
            .unwrap_or(1);
        for _ in 0..cols {
            w.write_event(Event::Empty(BS::new("w:gridCol"))).unwrap();
        }
    } else {
        for mm in &t.col_mm {
            let mut g = BS::new("w:gridCol");
            let tw = (mm * 20.0 * 72.0 / 25.4).round() as i64;
            g.push_attribute(("w:w", tw.to_string().as_str()));
            w.write_event(Event::Empty(g)).unwrap();
        }
    }
    // The grid before the change (`w:tblGridChange`, 17.13.5.33), last in CT_TblGrid
    for r in t.revs_at(typeset::TableRevAt::Grid) {
        let x = crate::revision::element_xml(r, crate::revision::next_id());
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    w.write_event(Event::End(BytesEnd::new("w:tblGrid"))).unwrap();
}

/// The exceptions of a row to the properties of the table (`w:tblPrEx`)
fn exceptions(w: &mut Out, t: &typeset::Table, ri: usize) {
    // `w:tblPrExChange` (17.13.5.35): the exceptions of the row are not held,
    // only the change
    if t.revs_at(typeset::TableRevAt::RowEx(ri)).next().is_some() {
        let mut x = String::from("<w:tblPrEx>");
        for r in t.revs_at(typeset::TableRevAt::RowEx(ri)) {
            x.push_str(&crate::revision::element_xml(r, crate::revision::next_id()));
        }
        x.push_str("</w:tblPrEx>");
        let _ = w.get_mut().write_all(x.as_bytes());
    } else if let Some(x) = t.row_pr_ex.get(ri).filter(|x| !x.is_empty()) {
        // The exceptions of the row as the file wrote them (17.4.61), the first child of `w:tr`
        let _ = w.get_mut().write_all(x.as_bytes());
    }
}

/// The columns a row leaves free at one end (`w:gridBefore`, `w:gridAfter`) and their width
type Pad = Option<(usize, Option<typeset::StatedWidth>)>;

/// Whether nothing was typed in a cell
fn untouched(c: &typeset::Cellbox) -> bool {
    c.paragraphs.iter().all(|p| {
        p.runs.iter().all(|r| r.text.is_empty()) && p.images.is_empty() && p.images_new.is_empty()
            && p.anchors.is_empty() && p.nested.is_none()
    })
}

/// The cells that stand for `w:gridBefore` / `w:gridAfter` are not
/// written as cells (17.4.15, 17.4.14) unless something was typed in
/// them. A pad that is not at its end of the row (a cell was added
/// beside it) stays a cell
fn pad_at_start(row: &[typeset::Cellbox]) -> Pad {
    row.first().filter(|c| matches!(c.row_pad, Some(typeset::RowPad { after: false, .. })) && untouched(c))
        .map(|c| (c.span(), c.row_pad.and_then(|p| p.w)))
}

/// The columns left free at the end of the row ([`pad_at_start`])
fn pad_at_end(row: &[typeset::Cellbox]) -> Pad {
    (row.len() > usize::from(pad_at_start(row).is_some()))
        .then(|| row.last()).flatten()
        .filter(|c| matches!(c.row_pad, Some(typeset::RowPad { after: true, .. })) && untouched(c))
        .map(|c| (c.span(), c.row_pad.and_then(|p| p.w)))
}

/// `w:trPr`: the properties of a row, when it has any
fn row_props(w: &mut Out, t: &typeset::Table, ri: usize, pad_before: Pad, pad_after: Pad) {
    // 行の高さ。0 は「中身なり」なので何も書きません
    let h = t.row_mm.get(ri).copied().unwrap_or(0.0);
    // **見出しの行**(`w:tblHeader`)は最初の行だけです
    let heading = t.header_row && ri == 0;
    let keep_row = t.row_keep.get(ri).copied().unwrap_or(false);
    let row_revs: Vec<&typeset::Revision> = t.revs_at(typeset::TableRevAt::Row(ri)).collect();
    let row_jc = t.row_jc.get(ri).copied().flatten();
    // What the row's `w:trPr` held that the model has no field for: `w:cnfStyle` and an explicit
    // `w:cantSplit w:val="0"` (not written beside the model's own `w:cantSplit`)
    let row_raw = t.row_pr_raw.get(ri).map(|x| {
        let mut x = x.clone();
        if keep_row {
            while let Some(i) = x.find("<w:cantSplit") {
                let j = x[i..].find("/>").map_or(x.len(), |j| i + j + 2);
                x.replace_range(i..j, "");
            }
        }
        x
    }).filter(|x| !x.is_empty());
    let any = row_raw.is_some() || h > 0.0 || heading || keep_row || row_jc.is_some() || pad_before.is_some() || pad_after.is_some() || !row_revs.is_empty();
    if !any {
        return;
    }
    w.write_event(Event::Start(BS::new("w:trPr"))).unwrap();
    // The order of Word: gridBefore, gridAfter, wBefore, wAfter,
    // cantSplit, trHeight, tblHeader (CT_TrPrBase is a choice, so any
    // order is valid)
    for (tag, pad) in [("w:gridBefore", pad_before), ("w:gridAfter", pad_after)] {
        if let Some((n, _)) = pad {
            let mut e = BS::new(tag);
            e.push_attribute(("w:val", n.to_string().as_str()));
            w.write_event(Event::Empty(e)).unwrap();
        }
    }
    for (tag, pad) in [("w:wBefore", pad_before), ("w:wAfter", pad_after)] {
        if let Some((_, Some(sw))) = pad {
            let mut e = BS::new(tag);
            e.push_attribute(("w:w", sw.w.to_string().as_str()));
            e.push_attribute(("w:type", sw.type_name()));
            w.write_event(Event::Empty(e)).unwrap();
        }
    }
    if let Some(x) = &row_raw {
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    // The alignment the row stated (`w:jc`, 17.4.79)
    if let Some(a) = row_jc {
        let mut e = BS::new("w:jc");
        e.push_attribute(("w:val", a.as_docx()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // A row that cannot split across pages (`w:cantSplit`, 17.4.6)
    if keep_row {
        w.write_event(Event::Empty(BS::new("w:cantSplit"))).unwrap();
    }
    if h > 0.0 {
        row_height(w, t, ri, h);
    }
    // 並びは CT_TrPr のとおり trHeight の後です
    if heading {
        w.write_event(Event::Empty(BS::new("w:tblHeader"))).unwrap();
    }
    // An inserted or deleted row, then the old row properties (CT_TrPr,
    // 17.13.5.17, 17.13.5.13, 17.13.5.37)
    for r in &row_revs {
        let x = crate::revision::element_xml(r, crate::revision::next_id());
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    w.write_event(Event::End(BytesEnd::new("w:trPr"))).unwrap();
}

/// `w:trHeight`: the height of a row in mm
fn row_height(w: &mut Out, t: &typeset::Table, ri: usize, h: f32) {
    let mut e = BS::new("w:trHeight");
    let tw = (h * 1440.0 / 25.4).round().max(1.0) as u32;
    let tw = tw.to_string();
    e.push_attribute(("w:val", tw.as_str()));
    // **固定の行は固定のまま返します**(`w:hRule`、ECMA-376
    // 17.4.80)。`exact` は中身が多くても伸びない高さ、
    // `atLeast` は下限です。いつも `atLeast` と書いていたので、
    // Word の請求書の型紙 0644da1f を開いて保存しただけで
    // 4.3pt 固定の行が中身なりの 25.1pt に伸び、本文が 21pt
    // 下がって 1 頁が 2 頁になっていました(2026-09-21 発注者)
    let exact = t.row_exact.get(ri).copied().unwrap_or(false);
    // The rule as the file stated it while the row is not fixed: an omitted rule is
    // `auto` (17.4.80), not `atLeast`
    match (exact, t.row_hrule.get(ri).copied().unwrap_or(0)) {
        (false, 1) => {}
        (false, 2) => e.push_attribute(("w:hRule", "auto")),
        _ => e.push_attribute(("w:hRule", if exact { "exact" } else { "atLeast" })),
    }
    w.write_event(Event::Empty(e)).unwrap();
}

/// `w:tcPr`: the properties of a cell, when it has any. `at` is its row and its place among the
/// cells that are written, `ci` its first column in the grid
fn cell_props(w: &mut Out, t: &typeset::Table, cell: &typeset::Cellbox, at: (usize, usize), ci: usize) {
    // セル結合を返す(読んだものを捨てると様式の枠が壊れる)
    // セルの幅。**格子(w:tblGrid)だけでは足りません** —
    // Word も python-docx もセルごとの `w:tcW` を見ます
    // (2026-08-27 に python-docx で開いて気づきました)
    let cw: f32 = (0..cell.span())
        .filter_map(|k| t.col_mm.get(ci + k))
        .sum();
    let cb = cell.borders;
    let own_edges = [cb.top, cb.left, cb.bottom, cb.right].iter().any(|v| v.is_some());
    let diagonals = cb.diag_down || cb.diag_up || (4..6).any(|i| cb.pen_to_write(i).is_some());
    let cell_revs: Vec<&typeset::Revision> = t.revs_at(typeset::TableRevAt::Cell(at.0, at.1)).collect();
    let any = cell.col_span > 1
        || !cell_revs.is_empty()
        || cell.v_merge != VMerge::None
        || cell.valign != book::VAlign::Top
        || cell.valign_explicit
        || cw > 0.0
        || diagonals
        || own_edges
        || cell.mar_mm.is_some()
        || cell.fit_text
        || cell.text_dir.is_some()
        || cell.hide_mark
        || cell.cnf_style.is_some()
        || cell.no_wrap.is_some()
        || cell.shade.is_some()
        || cell.shade_explicit;
    if !any {
        return;
    }
    w.write_event(Event::Start(BS::new("w:tcPr"))).unwrap();
    // The conditional formatting mark the file wrote (`w:cnfStyle`, 17.4.7), first in CT_TcPrBase
    if let Some(x) = &cell.cnf_style {
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    if cw > 0.0 {
        let mut e = BS::new("w:tcW");
        let tw = (cw * 1440.0 / 25.4).round().max(1.0) as u32;
        let tw = tw.to_string();
        // The width the file stated, while the grid gives the cell the width it gave then
        match cell.tcw.filter(|(_, at)| *at == tw.parse::<i32>().unwrap_or(-1)) {
            Some((s, _)) => {
                e.push_attribute(("w:w", s.w.to_string().as_str()));
                e.push_attribute(("w:type", s.type_name()));
            }
            None => {
                e.push_attribute(("w:w", tw.as_str()));
                e.push_attribute(("w:type", "dxa"));
            }
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    if cell.col_span > 1 {
        let mut g = BS::new("w:gridSpan");
        let v = cell.col_span.to_string();
        g.push_attribute(("w:val", v.as_str()));
        w.write_event(Event::Empty(g)).unwrap();
    }
    match cell.v_merge {
        VMerge::Start => {
            let mut m = BS::new("w:vMerge");
            m.push_attribute(("w:val", "restart"));
            w.write_event(Event::Empty(m)).unwrap();
        }
        VMerge::Continue => {
            // val 無しが「続き」(docx の既定)
            w.write_event(Event::Empty(BS::new("w:vMerge"))).unwrap();
        }
        VMerge::None => {}
    }
    if own_edges || diagonals {
        cell_borders(w, cb);
    }
    cell_shading(w, cell);
    // Do not wrap the content (`w:noWrap`, 17.4.29), after `w:shd`
    // and before `w:tcMar`
    if let Some(v) = cell.no_wrap {
        let mut e = BS::new("w:noWrap");
        if !v {
            e.push_attribute(("w:val", "0"));
        }
        w.write_event(Event::Empty(e)).unwrap();
    }
    // **このセルだけの余白**(`w:tcMar`)
    if let Some(m) = cell.mar_mm {
        w.write_event(Event::Start(BS::new("w:tcMar"))).unwrap();
        for (the_name, mm) in
            [("top", m[0]), ("left", m[3]), ("bottom", m[2]), ("right", m[1])]
        {
            if mm == typeset::MARGIN_UNSTATED {
                continue; // a side the document did not name
            }
            let tag = format!("w:{the_name}");
            let mut e = BS::new(tag.as_str());
            let tw = ((mm * 1440.0 / 25.4).round() as i64).max(0).to_string();
            e.push_attribute(("w:w", tw.as_str()));
            e.push_attribute(("w:type", "dxa"));
            w.write_event(Event::Empty(e)).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("w:tcMar"))).unwrap();
    }
    // The direction of the text in the cell (`w:textDirection`,
    // 17.4.72), after `w:tcMar` and before `w:tcFitText`
    if let Some(d) = cell.text_dir {
        let mut e = BS::new("w:textDirection");
        e.push_attribute(("w:val", d.as_docx()));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // **セルの幅いっぱいに字を配る**(`w:tcFitText`)
    if cell.fit_text {
        w.write_event(Event::Empty(BS::new("w:tcFitText"))).unwrap();
    }
    // 縦位置。**docx の既定は上揃え**なので、上のときは
    // 何も書きません(書くと原本と差分が出ます)
    // A "top" the file stated is written back as well: a table
    // style's band gives its own vAlign only to a cell that says
    // none (ECMA-376 17.7.6)
    if let Some(v) = match cell.valign {
        book::VAlign::Middle => Some("center"),
        book::VAlign::Bottom => Some("bottom"),
        _ if cell.valign_explicit => Some("top"),
        _ => None,
    } {
        let mut e = BS::new("w:vAlign");
        e.push_attribute(("w:val", v));
        w.write_event(Event::Empty(e)).unwrap();
    }
    // Leave the end-of-cell mark out of the row height
    // (`w:hideMark`, 17.4.21), last in CT_TcPrBase
    if cell.hide_mark {
        w.write_event(Event::Empty(BS::new("w:hideMark"))).unwrap();
    }
    // `w:cellIns`, `w:cellDel`, `w:cellMerge`, then `w:tcPrChange`
    // (CT_TcPr, 17.13.5.2, 17.13.5.1, 17.13.5.3, 17.13.5.36)
    for r in &cell_revs {
        let x = crate::revision::element_xml(r, crate::revision::next_id());
        let _ = w.get_mut().write_all(x.as_bytes());
    }
    w.write_event(Event::End(BytesEnd::new("w:tcPr"))).unwrap();
}

/// The cell's borders (`w:tcBorders`, ECMA-376 17.4.66): the four
/// edges and the diagonals, in the order of CT_TcBorders
/// (top, left, bottom, right, tl2br, tr2bl)
fn cell_borders(w: &mut Out, cb: typeset::CellBorders) {
    // The diagonals: the model holds on or off; the pen of the file is kept
    // while it agrees ([`typeset::CellBorders::pen_to_write`])
    let diag_pens = [cb.pen_to_write(4), cb.pen_to_write(5)];
    // The edges the cell names itself (`w:tcBorders`, ECMA-376
    // 17.4.66). An edge it does not name (`None`) is not written: it
    // would silently override the table's or the style's rule. Each
    // edge also carries what the model holds of its pen: the width
    // and line count of the top and bottom edges, the colour of all
    // four. The left and right widths and the line styles other than
    // single, double and triple (17.18.2 ST_Border) are not held.
    let edge_kind = [
        ("top", cb.top, cb.top_pt, cb.top_lines, cb.top_rgb),
        ("left", cb.left, cb.left_pt, cb.left_lines, cb.left_rgb),
        ("bottom", cb.bottom, cb.bottom_pt, cb.bottom_lines, cb.bottom_rgb),
        ("right", cb.right, cb.right_pt, cb.right_lines, cb.right_rgb),
    ];
    w.write_event(Event::Start(BS::new("w:tcBorders"))).unwrap();
    // A side whose pen the file stated and the model still agrees
    // with is written as the file had it (a dotted line, a wide
    // edge); the others from the fields of the model
    for (i, (the_name, v, pt, lines, rgb)) in edge_kind.into_iter().enumerate() {
        if let Some(pen) = cb.pen_to_write(i) {
            edge_as_read(w, the_name, pen);
        } else if let Some(draw) = v {
            edge(w, the_name, draw, pt, lines, rgb);
        }
    }
    // The pen of a diagonal line not stated by the file: single, 0.5pt
    for (i, (the_name, draw)) in [("tl2br", cb.diag_down), ("tr2bl", cb.diag_up)].into_iter().enumerate() {
        if let Some(pen) = diag_pens[i] {
            edge_as_read(w, the_name, pen);
        } else if draw {
            edge(w, the_name, true, 0.0, 1, None);
        }
    }
    w.write_event(Event::End(BytesEnd::new("w:tcBorders"))).unwrap();
}

/// One edge of a cell from what the model holds of it
fn edge(w: &mut Out, the_name: &str, draw: bool, pt: f32, lines: u8, rgb: Option<[u8; 3]>) {
    let tag = format!("w:{the_name}");
    let mut e = BS::new(tag.as_str());
    if draw {
        // `pt` is the space all the lines take together
        // (3 times `w:sz` for double, 5 for triple, as the
        // reader makes it); 0 is the ordinary 0.5pt
        let lines = lines.clamp(1, 3);
        let sz = if pt > 0.0 {
            (pt * 8.0 / (2 * lines - 1) as f32).round().clamp(2.0, 96.0) as u32
        } else {
            4
        };
        e.push_attribute(("w:val", match lines {
            2 => "double",
            3 => "triple",
            _ => "single",
        }));
        e.push_attribute(("w:sz", sz.to_string().as_str()));
        let color = rgb
            .map(|c| format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]))
            .unwrap_or_else(|| "auto".to_string());
        e.push_attribute(("w:color", color.as_str()));
    } else {
        // **Say "no line" outright** (as for the table's
        // borders): silence lets the table's or the
        // style's rule through
        e.push_attribute(("w:val", "nil"));
    }
    w.write_event(Event::Empty(e)).unwrap();
}

/// One edge of a cell as the file had it
fn edge_as_read(w: &mut Out, the_name: &str, pen: typeset::BorderPen) {
    let tag = format!("w:{the_name}");
    let mut e = BS::new(tag.as_str());
    for (k, v) in pen.attrs() {
        e.push_attribute((k, v.as_str()));
    }
    w.write_event(Event::Empty(e)).unwrap();
}

/// **The cell's fill** (`w:shd`, ECMA-376 17.4.33), after
/// `w:tcBorders` and before `w:tcMar` in the order of 17.4.66.
/// It was never written, so opening a document and saving it
/// took the colour out of every table. A cell that states no
/// fill writes `auto`, which keeps a table style's band off it
/// (2026-09-23)
fn cell_shading(w: &mut Out, cell: &typeset::Cellbox) {
    if cell.shade.is_none() && !cell.shade_explicit {
        return;
    }
    let mut e = BS::new("w:shd");
    // The pattern and the theme fill of the file, while the fill is the one it stated
    let kept = cell.shade_kept.as_ref().filter(|k| k.at == cell.shade);
    if let Some(k) = kept {
        for (n, v) in &k.attrs {
            e.push_attribute((n.as_str(), v.as_str()));
        }
    }
    if !kept.is_some_and(|k| k.attrs.iter().any(|(n, _)| n == "w:val")) {
        e.push_attribute(("w:val", "clear"));
    }
    if !kept.is_some_and(|k| k.attrs.iter().any(|(n, _)| n == "w:color")) {
        e.push_attribute(("w:color", "auto"));
    }
    e.push_attribute(("w:fill", cell.shade.as_deref().unwrap_or("auto")));
    w.write_event(Event::Empty(e)).unwrap();
}

/// The paragraphs of a cell
fn cell_content(w: &mut Out, cell: &typeset::Cellbox, imgn: &mut usize, media: &mut Vec<std::sync::Arc<Vec<u8>>>,
        cmts: &mut Vec<Comment>, bmn: &mut BmIds, trkn: &mut usize, author: &str, base: f32) {
    if cell.paragraphs.is_empty() {
        write_para(w, &Paragraph { line_spacing: 1.0, ..Default::default() },
             imgn, media, cmts, bmn, trkn, author, base);
    } else {
        let saved = sdt_enter();
        for p in &cell.paragraphs {
            write_para(w, p, imgn, media, cmts, bmn, trkn, author, base)
        }
        // Word does not open a cell that ends with a table: a paragraph comes after it
        if cell.paragraphs.last().is_some_and(|p| p.nested.is_some()) {
            write_para(w, &Paragraph { line_spacing: 1.0, ..Default::default() },
                 imgn, media, cmts, bmn, trkn, author, base);
        }
        sdt_leave(w, saved);
    }
}
