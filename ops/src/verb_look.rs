//! The verbs of the socket for formats, widths and heights, merged cells

use crate::*;

/// `autofit`
pub(crate) fn autofit(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let col = o.str("axis").as_deref() != Some("rows");
    h.settle();
    h.mark_once();
    match h.autofit(si, a, b, col) {
        Ok(n) => {
            if n > 0 {
                h.mark_dirty();
            }
            format!("{{\"ok\":true,\"count\":{n}}}")
        }
        Err(e) => err(&e),
    }
}

/// `merges`
pub(crate) fn merges(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let pairs = J::A(
        h.book().sheets[si]
            .merges
            .iter()
            .map(|(a, b)| J::A(vec![J::S(a.a1()), J::S(b.a1())]))
            .collect(),
    );
    format!("{{\"ok\":true,\"merges\":{}}}", pairs.to_json())
}

/// `merge`
pub(crate) fn merge(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    if h.book().sheets[si].is_data() {
        return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
    }
    h.settle();
    h.mark_once();
    let promoted = h.book_mut().sheets[si].merge(a, b);
    book::calc::recalc_book(h.book_mut(), si);
    h.mark_dirty();
    format!("{{\"ok\":true,\"promoted\":{promoted}}}")
}

/// `unmerge`
pub(crate) fn unmerge(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    h.settle();
    h.mark_once();
    let n = h.book_mut().sheets[si].unmerge(a, b);
    if n > 0 {
        h.mark_dirty();
    }
    format!("{{\"ok\":true,\"removed\":{n}}}")
}

/// `merge_area`
pub(crate) fn merge_area(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, _) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let sh = &h.book().sheets[si];
    let a1 = match sh.merges.iter().find(|(x, y)| {
        (x.row..=y.row).contains(&a.row) && (x.col..=y.col).contains(&a.col)
    }) {
        Some((x, y)) => format!("{}:{}", x.a1(), y.a1()),
        None => a.a1(),
    };
    format!("{{\"ok\":true,\"a1\":{}}}", J::S(a1).to_json())
}

/// `get_fmt`
pub(crate) fn get_fmt(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, _) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let sh = &h.book().sheets[si];
    let mut out: Vec<String> = vec!["\"ok\":true".into()];
    if let Some(c) = sh.get(a) {
        let f = &c.fmt;
        for (k, on) in [
            ("bold", f.bold),
            ("italic", f.italic),
            ("underline", f.underline),
            ("strike", f.strike),
            ("wrap", f.wrap),
            ("shrink", f.shrink),
            ("subscript", f.subscript),
            ("rtl_text", f.rtl_text),
            ("formula_hidden", f.formula_hidden),
        ] {
            if on {
                out.push(format!("\"{k}\":true"));
            }
        }
        if let Some(v) = &f.font {
            out.push(format!("\"font\":{}", J::S(v.clone()).to_json()));
        }
        if let Some(sc) = f.size_c {
            out.push(format!("\"size\":{}", sc as f64 / 100.0));
        }
        if let Some(v) = &f.color {
            out.push(format!("\"color\":{}", J::S(v.clone()).to_json()));
        }
        if let Some(v) = &f.fill {
            out.push(format!("\"fill\":{}", J::S(v.clone()).to_json()));
        }
        if let Some(v) = &f.number_format {
            out.push(format!("\"number_format\":{}", J::S(v.clone()).to_json()));
        }
        if let Some(v) = f.align.as_xlsx() {
            out.push(format!("\"horizontal\":\"{v}\""));
        }
        if let Some(v) = f.valign.as_xlsx() {
            out.push(format!("\"vertical\":\"{v}\""));
        }
        if f.indent > 0 {
            out.push(format!("\"indent\":{}", f.indent));
        }
        if let Some(v) = f.rotation {
            out.push(format!("\"rotation\":{v}"));
        }
        // ロックは**既定が真**なので、外れているときだけ言う
        if f.unlocked {
            out.push("\"locked\":false".into());
        }
    }
    format!("{{{}}}", out.join(","))
}

/// `set_fmt`
pub(crate) fn set_fmt(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    if h.book().sheets[si].is_data() {
        return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
    }
    let wrong = |k: &str| o.str(k).is_some_and(|c| !c.is_empty() && book::theme::rgb_digits(&c).is_none());
    if wrong("color") || wrong("fill") {
        return err("色は RRGGBB の形(16 進の 6 桁)で渡してください");
    }
    h.settle();
    h.mark_once();
    let sh = &mut h.book_mut().sheets[si];
    for r in a.row..=b.row {
        for c in a.col..=b.col {
            let p = book::Pos::new(r, c);
            let mut cell = sh.get(p).cloned().unwrap_or_else(|| book::Cell::input(""));
            let f = &mut cell.fmt;
            if o.has("bold") {
                f.bold = o.bool("bold").unwrap_or(false);
            }
            if o.has("italic") {
                f.italic = o.bool("italic").unwrap_or(false);
            }
            if o.has("underline") {
                f.underline = o.bool("underline").unwrap_or(false);
            }
            if o.has("strike") {
                f.strike = o.bool("strike").unwrap_or(false);
            }
            if o.has("wrap") {
                f.wrap = o.bool("wrap").unwrap_or(false);
            }
            if o.has("shrink") {
                f.shrink = o.bool("shrink").unwrap_or(false);
            }
            if o.has("font") {
                f.font = o.str("font");
            }
            if o.has("size") {
                f.size_c = o.num("size").map(|x| (x * 100.0).round() as u32);
            }
            if o.has("color") {
                f.color = o.str("color").and_then(|c| book::theme::rgb_digits(&c));
                f.color_theme = None;
            }
            if o.has("fill") {
                f.fill = o.str("fill").and_then(|c| book::theme::rgb_digits(&c));
                f.fill_theme = None;
            }
            if o.has("number_format") {
                f.number_format = o.str("number_format");
            }
            if o.has("horizontal") {
                f.align = o
                    .str("horizontal")
                    .map(|x| book::HAlign::from_xlsx(&x))
                    .unwrap_or_default();
            }
            if o.has("vertical") {
                f.valign = o
                    .str("vertical")
                    .map(|x| book::VAlign::from_xlsx(&x))
                    .unwrap_or_default();
            }
            // **記録した操作が走るために足した**(2026-08-16)。
            // 下付き・右横書き・字下げ・文字の向き・ロック・式を隠す
            if o.has("subscript") {
                f.subscript = o.bool("subscript").unwrap_or(false);
            }
            if o.has("rtl_text") {
                f.rtl_text = o.bool("rtl_text").unwrap_or(false);
            }
            if o.has("indent") {
                f.indent = o.num("indent").unwrap_or(0.0).clamp(0.0, 250.0) as u8;
            }
            if o.has("rotation") {
                f.rotation = o.num("rotation").map(|x| x as i32);
            }
            if o.has("locked") {
                f.unlocked = !o.bool("locked").unwrap_or(true);
            }
            if o.has("formula_hidden") {
                f.formula_hidden = o.bool("formula_hidden").unwrap_or(false);
            }
            sh.set(p, cell);
        }
    }
    h.mark_dirty();
    "{\"ok\":true}".into()
}

/// `clear_formats`
pub(crate) fn clear_formats(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    if h.book().sheets[si].is_data() {
        return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
    }
    h.settle();
    h.mark_once();
    let sh = &mut h.book_mut().sheets[si];
    let span = o.str("a1").and_then(|a1| {
        let mut it = a1.split(':');
        let a = it.next().and_then(book::Pos::parse)?;
        Some((a, it.next().and_then(book::Pos::parse).unwrap_or(a)))
    });
    let keys: Vec<book::Pos> = sh
        .cells
        .keys()
        .filter(|p| match span {
            Some((a, b)) => {
                (a.row..=b.row).contains(&p.row) && (a.col..=b.col).contains(&p.col)
            }
            None => true,
        })
        .cloned()
        .collect();
    let n = keys.len();
    for p in keys {
        let mut cell = sh.get(p).cloned().unwrap_or_default();
        cell.fmt = Default::default();
        sh.set(p, cell);
    }
    h.mark_dirty();
    format!("{{\"ok\":true,\"cells\":{n}}}")
}

/// `col_width`, `row_height`
pub(crate) fn col_width(h: &mut impl Host, o: &Jobj, cmd: &str) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let cols = cmd == "col_width";
    match o.num("value") {
        Some(v) => {
            h.settle();
            h.mark_once();
            let basis = h.book().col_basis;
            let sh = &mut h.book_mut().sheets[si];
            if cols {
                // The command speaks Excel's digits, as the xlsx does
                for c in a.col..=b.col {
                    sh.set_col_xlsx(c, v as f32, &basis);
                }
            } else {
                for r in a.row..=b.row {
                    sh.row_height.insert(r, v as f32);
                }
            }
            h.mark_dirty();
            "{\"ok\":true}".into()
        }
        None => {
            let basis = h.book().col_basis;
            let sh = &h.book().sheets[si];
            let vals: Vec<Option<f32>> = if cols {
                // Answered in Excel's digits, the unit the command takes
                (a.col..=b.col)
                    .map(|c| sh.col_xlsx_to_write(c, &basis).or(sh.default_col_xlsx_to_write(&basis)))
                    .collect()
            } else {
                (a.row..=b.row)
                    .map(|r| sh.row_height.get(&r).copied().or(sh.default_row_height))
                    .collect()
            };
            let same = vals.windows(2).all(|w| w[0] == w[1]);
            match (same, vals.first().copied().flatten()) {
                (true, Some(v)) => format!("{{\"ok\":true,\"value\":{v}}}"),
                _ => "{\"ok\":true,\"value\":null}".into(),
            }
        }
    }
}
