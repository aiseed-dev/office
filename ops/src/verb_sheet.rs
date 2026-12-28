//! The verbs of the socket for sheets, the page setup, the selection and pictures

use crate::*;

/// `select`
pub(crate) fn select(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    match h.select(si, a, b) {
        Ok(()) => "{\"ok\":true}".into(),
        Err(e) => err(&e),
    }
}

/// `activate_sheet`
pub(crate) fn activate_sheet(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    match h.activate_sheet(si) {
        Ok(()) => "{\"ok\":true}".into(),
        Err(e) => err(&e),
    }
}

/// `copy_sheet`
pub(crate) fn copy_sheet(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let name = o.str("new_name");
    match h.copy_sheet(si, name.as_deref()) {
        Ok(n) => format!("{{\"ok\":true,\"name\":{}}}", J::S(n).to_json()),
        Err(e) => err(&e),
    }
}

/// `delete_sheet`
pub(crate) fn delete_sheet(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    match h.delete_sheet(si) {
        Ok(n) => format!("{{\"ok\":true,\"name\":{}}}", J::S(n).to_json()),
        Err(e) => err(&e),
    }
}

/// `freeze`
pub(crate) fn freeze(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let (rows, cols) = (o.num("rows"), o.num("cols"));
    if rows.is_none() && cols.is_none() {
        match h.get_freeze(si) {
            Ok((r, c)) => format!("{{\"ok\":true,\"rows\":{r},\"cols\":{c}}}"),
            Err(e) => err(&e),
        }
    } else {
        match h.set_freeze(si, rows.unwrap_or(0.0) as u32, cols.unwrap_or(0.0) as u32)
        {
            Ok(()) => "{\"ok\":true}".into(),
            Err(e) => err(&e),
        }
    }
}

/// `sheet_visible`
pub(crate) fn sheet_visible(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    match o.bool("value") {
        None => {
            format!("{{\"ok\":true,\"visible\":{}}}", !h.book().sheets[si].hidden)
        }
        Some(v) => match h.set_sheet_hidden(si, !v) {
            Ok(()) => "{\"ok\":true}".into(),
            Err(e) => err(&e),
        },
    }
}

/// `page_setup`
pub(crate) fn page_setup(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let sh = &h.book().sheets[si];
    let margins = match sh.margins_mm {
        Some((l, r, t, b)) => {
            format!("[{l},{r},{t},{b}]")
        }
        None => "null".into(),
    };
    let areas = J::A(
        sh.print_areas
            .iter()
            .map(|(a, b)| J::S(format!("{}:{}", a.a1(), b.a1())))
            .collect(),
    );
    // タイトル列は列の名前で返す(openpyxl と同じ "A:B" の形)
    let letter = |c: u32| {
        let a1 = book::Pos::new(0, c).a1();
        a1.trim_end_matches(|ch: char| ch.is_ascii_digit()).to_string()
    };
    format!(
        "{{\"ok\":true,\"paper\":{},\"landscape\":{},\"margins_mm\":{},\"print_area\":{},\"title_rows\":{},\"title_cols\":{}}}",
        match sh.paper_size {
            Some(c) => J::N(f64::from(c)).to_json(),
            None => "null".into(),
        },
        sh.landscape,
        margins,
        areas.to_json(),
        match sh.print_title_rows {
            Some((a, b)) => J::S(format!("{}:{}", a + 1, b + 1)).to_json(),
            None => "null".into(),
        },
        match sh.print_title_cols {
            Some((a, b)) => J::S(format!("{}:{}", letter(a), letter(b))).to_json(),
            None => "null".into(),
        }
    )
}

/// `set_page_setup`
pub(crate) fn set_page_setup(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    h.settle();
    h.mark_once();
    let sh = &mut h.book_mut().sheets[si];
    if o.has("paper") {
        sh.paper_size = o.num("paper").map(|x| x as u32);
    }
    if o.has("landscape") {
        sh.landscape = o.bool("landscape").unwrap_or(false);
    }
    if o.has("scale") {
        sh.print_scale = o.num("scale").map(|x| x.clamp(10.0, 400.0) as u32);
        if sh.print_scale.is_some() {
            // 「ページに合わせる」と倍率は両立しない(xlsx も片方だけ)
            sh.fit_to_w = None;
            sh.fit_to_h = None;
        }
    }
    if o.has("fit_to_w") {
        sh.fit_to_w = o.num("fit_to_w").map(|x| x as u32);
    }
    if o.has("fit_to_h") {
        sh.fit_to_h = o.num("fit_to_h").map(|x| x as u32);
    }
    if o.has("print_gridlines") {
        sh.print_gridlines = o.bool("print_gridlines").unwrap_or(false);
    }
    if o.has("print_headings") {
        sh.print_headings = o.bool("print_headings").unwrap_or(false);
    }
    // 余白は4つの鍵で受ける(**浅い JSON の読み手に配列は無い** —
    // 依存を増やさない流儀のまま、mm を1つずつ)
    if ["margin_l", "margin_r", "margin_t", "margin_b"].iter().any(|k| o.has(k)) {
        let (l0, r0, t0, b0) = sh.margins_mm.unwrap_or((20.0, 20.0, 20.0, 20.0));
        let mm = |k: &str, now: f32| o.num(k).map(|x| x as f32).unwrap_or(now);
        sh.margins_mm = Some((
            mm("margin_l", l0),
            mm("margin_r", r0),
            mm("margin_t", t0),
            mm("margin_b", b0),
        ));
    }
    h.mark_dirty();
    "{\"ok\":true}".into()
}

/// `layout`
pub(crate) fn layout(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let sh = &h.book().sheets[si];
    // The column's width in points, from the sheet's millimetres and
    // the workbook's conversion (the same the screen and the print use)
    let basis = h.book().col_basis;
    let col_pt = |c: u32| -> f64 { f64::from(sh.col_width_mm(c, &basis)) * 72.0 / 25.4 };
    let row_pt = |r: u32| -> f64 {
        f64::from(sh.row_height.get(&r).copied().or(sh.default_row_height).unwrap_or(book::DEFAULT_ROW_PT))
    };
    let left: f64 = (0..a.col).map(col_pt).sum();
    let top: f64 = (0..a.row).map(row_pt).sum();
    let width: f64 = (a.col..=b.col).map(col_pt).sum();
    let height: f64 = (a.row..=b.row).map(row_pt).sum();
    format!(
        "{{\"ok\":true,\"left\":{left},\"top\":{top},\"width\":{width},\"height\":{height}}}"
    )
}

/// `pictures`
pub(crate) fn pictures(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let sh = &h.book().sheets[si];
    let items: Vec<J> = sh
        .images
        .iter()
        .chain(sh.images_new.iter())
        .map(|im| {
            J::A(vec![
                J::S(im.at.a1()),
                J::N(f64::from(im.width_px)),
                J::N(f64::from(im.height_px)),
            ])
        })
        .collect();
    format!("{{\"ok\":true,\"pictures\":{}}}", J::A(items).to_json())
}

/// `add_image`
pub(crate) fn add_image(h: &mut impl Host, o: &Jobj) -> String {
    let Some(hexdata) = o.str("data") else { return err("data がありません") };
    let Some(data) = unhex(&hexdata) else {
        return err("data が16進として読めません");
    };
    let Some((w, hh)) = image_px(&data) else {
        return err("PNG / JPEG として読めない(大きさが測れない)");
    };
    let (si, a, _) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    // 実寸を既定に、片方だけ渡されたら縦横比を保って合わせる
    let (w0, h0) = (w as f32, hh as f32);
    let (width, height) = match (o.num("width_px"), o.num("height_px")) {
        (Some(wq), Some(hq)) => (wq as f32, hq as f32),
        (Some(wq), None) => (wq as f32, wq as f32 * h0 / w0),
        (None, Some(hq)) => (hq as f32 * w0 / h0, hq as f32),
        (None, None) => (w0, h0),
    };
    h.settle();
    h.mark_once();
    h.book_mut().sheets[si].images_new.push(book::SheetImage {
        file: String::new(),
        look: Default::default(),
        at: a,
        dx_px: 0.0,
        dy_px: 0.0,
        width_px: width,
        height_px: height,
        data,
        z: 0,
    });
    h.mark_dirty();
    format!("{{\"ok\":true,\"width_px\":{width},\"height_px\":{height}}}")
}
