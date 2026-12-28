//! The XML of one worksheet, in the order of the schema

use super::*;

/// The beginning of a worksheet: `sheetPr`, `sheetViews` and `sheetFormatPr`
pub(super) fn head(w: &mut Out, sh: &Sheet) {
    // シート見出し(タブ)の色と「紙 N 枚に収める」の印。
    // schema ではどちらも worksheet の先頭(sheetPr)に入ります。
    // **印が無いと Excel は fitToWidth/fitToHeight を読みません**
    // (2026-08-31)。前は pageSetup の属性しか書いていなかったので、
    // こちらで紙に収める設定をしても Excel では効いていませんでした
    let fit = sh.fit_to_w.is_some() || sh.fit_to_h.is_some();
    if sh.tab_color.is_some() || fit || !sh.sheet_pr.is_empty() || !sh.outline_pr.is_empty()
        || !sh.page_setup_pr.is_empty()
    {
        let mut sp = BytesStart::new("sheetPr");
        for (k, v) in &sh.sheet_pr {
            sp.push_attribute((k.as_str(), v.as_str()));
        }
        w.write_event(Event::Start(sp)).unwrap();
        if let Some(c) = &sh.tab_color {
            let mut tc = BytesStart::new("tabColor");
            match sh.theme_colors.get(c).and_then(|t| t.strip_prefix("theme:")).and_then(|t| t.split_once(':')) {
                Some((i, tint)) => {
                    tc.push_attribute(("theme", i));
                    if !tint.is_empty() {
                        tc.push_attribute(("tint", tint));
                    }
                }
                // `rgb` is ARGB (ECMA-376 18.8.19): a colour of six digits gets the alpha `FF`
                None if c.len() == 6 => tc.push_attribute(("rgb", format!("FF{c}").as_str())),
                None => tc.push_attribute(("rgb", c.as_str())),
            }
            w.write_event(Event::Empty(tc)).unwrap();
        }
        if !sh.outline_pr.is_empty() {
            let mut op = BytesStart::new("outlinePr");
            for (k, v) in &sh.outline_pr {
                op.push_attribute((k.as_str(), v.as_str()));
            }
            w.write_event(Event::Empty(op)).unwrap();
        }
        if fit || !sh.page_setup_pr.is_empty() {
            let mut pp = BytesStart::new("pageSetUpPr");
            if fit {
                pp.push_attribute(("fitToPage", "1"));
            }
            for (k, v) in &sh.page_setup_pr {
                pp.push_attribute((k.as_str(), v.as_str()));
            }
            w.write_event(Event::Empty(pp)).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("sheetPr"))).unwrap();
    }
    // 画面の見え方(schema では sheetPr の次)。右から左・固定枠・格子線・
    // 倍率がここに集まる。**rtl のときだけ書いていたので固定枠を置く場所が
    // なかった** — 常に書き、中身は持っているものだけを載せる
    {
        w.write_event(Event::Start(BytesStart::new("sheetViews"))).unwrap();
        let mut sv = BytesStart::new("sheetView");
        if sh.rtl {
            sv.push_attribute(("rightToLeft", "1"));
        }
        // 読んだときだけ返す(None は原文に無かった = Excel の既定)。
        // 既定を書き足さないので、触っていない帳票の差分が増えない
        let b10 = |v: bool| if v { "1" } else { "0" };
        if let Some(v) = sh.show_formulas {
            sv.push_attribute(("showFormulas", b10(v)));
        }
        if let Some(v) = sh.show_gridlines {
            sv.push_attribute(("showGridLines", b10(v)));
        }
        if let Some(z) = sh.zoom_scale {
            sv.push_attribute(("zoomScale", z.to_string().as_str()));
        }
        for (k, v) in &sh.view_extra {
            sv.push_attribute((k.as_str(), v.as_str()));
        }
        sv.push_attribute(("workbookViewId", "0"));
        // The panes and selections of the file stay while the frozen pane is as it was
        let kept_view: &[String] = if sh.view_children.0 == sh.freeze { &sh.view_children.1 } else { &[] };
        match sh.freeze {
            None if kept_view.is_empty() => w.write_event(Event::Empty(sv)).unwrap(),
            None => {
                w.write_event(Event::Start(sv)).unwrap();
                for k in kept_view {
                    w.get_mut().write_all(k.as_bytes()).unwrap();
                }
                w.write_event(Event::End(BytesEnd::new("sheetView"))).unwrap();
            }
            Some(f) => {
                w.write_event(Event::Start(sv)).unwrap();
                let mut p = BytesStart::new("pane");
                // **xSplit が列、ySplit が行。** 0 の側は書かない
                // (Excel は書かない。書くと「0列を固定」の余計な指定になる)
                if f.frozen_columns > 0 {
                    p.push_attribute(("xSplit", f.frozen_columns.to_string().as_str()));
                }
                if f.frozen_rows > 0 {
                    p.push_attribute(("ySplit", f.frozen_rows.to_string().as_str()));
                }
                // 止めた枠のすぐ右下のセル = 繰る側の左上
                let tl = Pos::new(f.frozen_rows, f.frozen_columns);
                p.push_attribute(("topLeftCell", tl.a1().as_str()));
                // 動く側の枠。行だけ止めれば下、列だけ止めれば右、両方なら右下
                p.push_attribute((
                    "activePane",
                    match (f.frozen_rows > 0, f.frozen_columns > 0) {
                        (true, true) => "bottomRight",
                        (true, false) => "bottomLeft",
                        _ => "topRight",
                    },
                ));
                p.push_attribute(("state", "frozen"));
                w.write_event(Event::Empty(p)).unwrap();
                for k in kept_view {
                    w.get_mut().write_all(k.as_bytes()).unwrap();
                }
                w.write_event(Event::End(BytesEnd::new("sheetView"))).unwrap();
            }
        }
        w.write_event(Event::End(BytesEnd::new("sheetViews"))).unwrap();
    }
    // **行の既定の高さは必ず書き、`customHeight="1"` を付けます**(2026-09-08、
    // Excel と並べて見つけた)。付けないと Excel は defaultRowHeight を無視して
    // 標準の書体から高さを決め直すので(游ゴシック 12pt で 20pt)、高さを
    // 言っていない行がこちらの紙と合わない。
    // グループ化があるときは深さの最大も書く(Excel のアウトライン欄の
    // 1 2 3 ボタンがこれを見る)。cols より前が作法
    {
        let mut fp = BytesStart::new("sheetFormatPr");
        let dh = sh.default_row_height.unwrap_or(book::DEFAULT_ROW_PT);
        // The base of the default column width, as it was read; without
        // it a column that states no width comes back at 8 digits
        if let Some(bw) = sh.base_col_xlsx {
            fp.push_attribute(("baseColWidth", bw.to_string().as_str()));
        }
        fp.push_attribute(("defaultRowHeight", dh.to_string().as_str()));
        if !sh.default_row_auto {
            fp.push_attribute(("customHeight", "1"));
        }
        if let Some(m) = sh.row_outline.values().max() {
            fp.push_attribute(("outlineLevelRow", m.to_string().as_str()));
        }
        if let Some(m) = sh.col_outline.values().max() {
            fp.push_attribute(("outlineLevelCol", m.to_string().as_str()));
        }
        w.write_event(Event::Empty(fp)).unwrap();
    }
}

/// `<cols>`: the widths, the outline and the styles of the columns
pub(super) fn cols(w: &mut Out, book: &Book, sh: &Sheet, looks: &StylesOut) {
    let StylesOut { orig_fmts, style_idx, .. } = looks;
    let styles_kept = looks.styles_kept;
    // 列幅・列のグループ化。読んだものを返す(捨てると帳票の形が変わる)。
    // 同じ指定が並ぶ区間は1つの col にまとめる
    //
    // The widths are millimetres inside, turned back into Excel's digits
    // with the workbook's conversion; a column that kept its width writes
    // the number it was read with (`col_xlsx_to_write`)
    let basis = book.col_basis;
    // The style of a column is the number of the original file's `xf`
    // (the format the app holds for the column; a number of the file whose format the model
    // cannot hold, a plain one, stays while the column has no format of its own)
    let col_xf = |c: u32| -> Option<u32> {
        match sh.col_fmt.get(&c) {
            Some(f) => looks.line_kept(sh.col_xf.get(&c), f)
                .filter(|_| styles_kept)
                .or_else(|| style_idx.get(f).map(|i| *i as u32))
                .filter(|i| *i > 0),
            None if styles_kept => sh.col_xf.get(&c).copied().filter(|x| {
                orig_fmts.as_ref().and_then(|v| v.get(*x as usize)).is_none_or(|f| f.is_plain())
            }),
            None => None,
        }
    };
    let default_xf = if styles_kept { sh.default_col_xf } else { None };
    if !sh.col_mm.is_empty()
        || sh.default_col_mm.is_some()
        || !sh.col_outline.is_empty()
        || !sh.col_hidden.is_empty()
        || !sh.col_collapsed.is_empty()
        || !sh.col_fmt.is_empty()
        || !sh.col_xf.is_empty() && styles_kept
        || default_xf.is_some()
    {
        w.write_event(Event::Start(BytesStart::new("cols"))).unwrap();
        let default_width = sh.default_col_xlsx_to_write(&basis);
        // 列ごとの指定(幅・深さ・畳み・書式)をひとつの走査にまとめる
        let mut marks: std::collections::BTreeSet<u32> =
            sh.col_mm.keys().copied().collect();
        marks.extend(sh.col_outline.keys().copied());
        marks.extend(sh.col_hidden.iter().copied());
        marks.extend(sh.col_collapsed.iter().copied());
        if styles_kept {
            marks.extend(sh.col_xf.keys().copied());
        }
        marks.extend(sh.col_fmt.keys().copied());
        type Spec = (Option<f32>, Option<u8>, bool, Option<u32>, bool);
        let spec = |c: u32| -> Spec {
            (
                sh.col_xlsx_to_write(c, &basis),
                sh.col_outline.get(&c).copied(),
                sh.col_hidden.contains(&c),
                col_xf(c),
                sh.col_collapsed.contains(&c),
            )
        };
        let same = |a: &Spec, b: &Spec| {
            a.1 == b.1
                && a.2 == b.2
                && a.3 == b.3
                && a.4 == b.4
                && match (a.0, b.0) {
                    (Some(x), Some(y)) => (x - y).abs() < 1e-6,
                    (None, None) => true,
                    _ => false,
                }
        };
        // The columns that nothing is said of get the default width and style. Ranges of
        // `col` must not overlap (18.3.1.13), so the default fills the gaps
        let has_default = default_width.is_some() || default_xf.is_some();
        let no_width = default_width.or_else(|| {
            Some(basis.mm_to_chars(basis.default_mm(sh.base_col_xlsx.unwrap_or(8.0))))
        });
        let mut put_col = |c0: u32, c1: u32, sp: &Spec, default: bool| {
            let mut e = BytesStart::new("col");
            e.push_attribute(("min", (c0 + 1).to_string().as_str()));
            e.push_attribute(("max", (c1 + 1).to_string().as_str()));
            if default {
                if let Some(dw) = default_width {
                    e.push_attribute(("width", dw.to_string().as_str()));
                }
                if let Some(x) = default_xf {
                    e.push_attribute(("style", x.to_string().as_str()));
                }
            } else {
                // A column without a width of its own still gets one: Euro-Office
                // writes the sheet's default width there (and a width of 0 hides
                // a column that has none when it reads the file back)
                if let Some(wd) = sp.0.or(no_width) {
                    e.push_attribute(("width", wd.to_string().as_str()));
                }
                if let Some(x) = sp.3 {
                    e.push_attribute(("style", x.to_string().as_str()));
                }
                if sp.0.is_some() {
                    e.push_attribute(("customWidth", "1"));
                }
                if let Some(l) = sp.1 {
                    e.push_attribute(("outlineLevel", l.to_string().as_str()));
                }
                if sp.2 {
                    e.push_attribute(("hidden", "1"));
                }
                // The summary column of a collapsed group (18.3.1.13 col@collapsed)
                if sp.4 {
                    e.push_attribute(("collapsed", "1"));
                }
            }
            w.write_event(Event::Empty(e)).unwrap();
        };
        let cols: Vec<u32> = marks.into_iter().collect();
        let mut i = 0;
        let mut next = 0u32;
        while i < cols.len() {
            let c0 = cols[i];
            let sp = spec(c0);
            let mut c1 = c0;
            while i + 1 < cols.len() && cols[i + 1] == c1 + 1 && same(&spec(cols[i + 1]), &sp)
            {
                c1 = cols[i + 1];
                i += 1;
            }
            if has_default && c0 > next {
                put_col(next, c0 - 1, &sp, true);
            }
            put_col(c0, c1, &sp, false);
            next = c1 + 1;
            i += 1;
        }
        if has_default && next <= 16383 {
            put_col(next, 16383, &(None, None, false, None, false), true);
        }
        w.write_event(Event::End(BytesEnd::new("cols"))).unwrap();
    }
}

/// `<sheetData>`: the rows and their cells
pub(super) fn rows(w: &mut Out, book: &Book, sh: &Sheet, looks: &StylesOut, strings: &Strings) {
    let StylesOut { orig_fmts, style_idx, .. } = looks;
    let styles_kept = looks.styles_kept;
    let Strings { idx, idx_plain, .. } = strings;
    w.write_event(Event::Start(BytesStart::new("sheetData"))).unwrap();

    let mut rows: std::collections::BTreeMap<u32, Vec<(&Pos, &Cell)>> = Default::default();
    for (p, c) in &sh.cells { rows.entry(p.row).or_default().push((p, c)); }
    // Rows with no cells still get a <row> when they are grouped, hidden
    // or have their own height (a form's empty spacer rows)
    for r in sh.row_outline.keys().chain(sh.row_collapsed.iter()).chain(sh.row_hidden.iter()).chain(sh.filter_hidden.iter()).chain(sh.row_height.keys()) {
        rows.entry(*r).or_default();
    }
    if styles_kept {
        for r in sh.row_xf.keys() {
            rows.entry(*r).or_default();
        }
    }
    for r in sh.row_fmt.keys() {
        rows.entry(*r).or_default();
    }
    for (r, cells) in rows {
        let mut row = BytesStart::new("row");
        row.push_attribute(("r", (r + 1).to_string().as_str()));
        if let Some(h) = sh.row_height.get(&r) {
            row.push_attribute(("ht", h.to_string().as_str()));
            // An automatic height read from the file stays automatic
            // while it is unchanged (Sheet::row_height_auto)
            if sh.row_height_auto.get(&r) != Some(h) {
                row.push_attribute(("customHeight", "1"));
            }
        }
        if let Some(l) = sh.row_outline.get(&r) {
            row.push_attribute(("outlineLevel", l.to_string().as_str()));
        }
        if sh.row_hidden.contains(&r) || sh.filter_hidden.contains(&r) {
            row.push_attribute(("hidden", "1"));
        }
        // The summary row of a collapsed group (18.3.1.73 row@collapsed)
        if sh.row_collapsed.contains(&r) {
            row.push_attribute(("collapsed", "1"));
        }
        let row_style: Option<u32> = match sh.row_fmt.get(&r) {
            Some(f) => looks.line_kept(sh.row_xf.get(&r), f)
                .filter(|_| styles_kept)
                .or_else(|| style_idx.get(f).map(|i| *i as u32))
                .filter(|i| *i > 0),
            None if styles_kept => sh.row_xf.get(&r).copied().filter(|x| {
                orig_fmts.as_ref().and_then(|v| v.get(*x as usize)).is_none_or(|f| f.is_plain())
            }),
            None => None,
        };
        if let Some(x) = row_style {
            row.push_attribute(("s", x.to_string().as_str()));
            row.push_attribute(("customFormat", "1"));
        }
        w.write_event(Event::Start(row)).unwrap();
        for (p, c) in cells {
            let mut ce = BytesStart::new("c");
            ce.push_attribute(("r", p.a1().as_str()));
            let mut show_ph = false;
            let (ty, text) = match &c.value {
                Value::Text(t) => {
                    let ruby = sh.phonetics.get(p).filter(|r| !r.is_empty()).cloned();
                    let seg = ruby.as_ref().and_then(|_| sh.phonetic_seg.get(p)).cloned();
                    // The cell shows its reading (`ph`, ECMA-376 18.3.1.4)
                    if ruby.is_some() && sh.phonetic_show.contains(p) {
                        show_ph = true;
                    }
                    let look = sh.phonetic_look.get(p);
                    let rich = rich_out(book, sh, p, c, t);
                    if ruby.is_none() && look.is_none() && rich.is_none() {
                        if c.formula.is_some() {
                            // The text a formula gives (ST_CellType `str`, ECMA-376 18.18.11)
                            ("str", escape_controls(t))
                        } else {
                            ("s", idx_plain[t.as_str()].to_string())
                        }
                    } else {
                        let i = idx[&(t.clone(), ruby, seg, look_key(look), rich.as_ref().map(|r| format!("{r:?}")))];
                        ("s", i.to_string())
                    }
                }
                Value::Number(n) => ("", n.to_string()),
                // A moment with a zone keeps its formula (ZONED, TO_ZONE),
                // which is what brings the zone back. The value written is
                // the clock time in that zone, the local time that
                // ECMA-376 18.17.4.1 says serial date-times are
                v @ Value::Zoned { .. } => ("", v.local_serial().to_string()),
                Value::Bool(b) => ("b", (*b as u8).to_string()),
                // **Excel に無いエラーの字は書かない。** エンジンの `#ERROR!`
                // (式が読めない)を `<v>` に書くと、Excel は壊れたファイルと
                // 見て開かない(2026-09-08、棚卸表で見つけた)。Excel の
                // エラーの字だけ通し、他は #VALUE! にする
                Value::Error(e) => ("e", excel_error(e).to_string()),
                Value::Empty => ("", String::new()),
            };
            if !ty.is_empty() { ce.push_attribute(("t", ty)); }
            if show_ph { ce.push_attribute(("ph", "1")); }
            // 書式は styles.xml 側にあり、ここは索引だけ。
            // 触っていないセルは**原本の索引のまま**(書式の据え置き)
            if let Some(i) = looks.line_kept(sh.style_of.get(p), &c.fmt) {
                if i > 0 {
                    ce.push_attribute(("s", i.to_string().as_str()));
                }
            } else if let Some(s) = style_idx.get(&c.fmt).filter(|i| **i > 0) {
                ce.push_attribute(("s", s.to_string().as_str()));
            }
            // A dynamic array carries the cell metadata record 1 (`cm`), the XLDAPR mark in
            // xl/metadata.xml; without it Excel 365 treats the formula as a legacy one
            let dyn_ref = dynamic_ref(sh, p, c);
            if dyn_ref.is_some() {
                ce.push_attribute(("cm", "1"));
            }
            w.write_event(Event::Start(ce)).unwrap();
            if let Some(f) = &c.formula {
                let mut fe = BytesStart::new("f");
                // 昔ながらの配列数式は t="array" と覆う範囲を添えて返す。
                // **返さないと、開いて保存しただけで普通の式に落ちる**
                if let Some((h, wd)) = sh.cse.get(p) {
                    let end = Pos::new(p.row + h - 1, p.col + wd - 1);
                    fe.push_attribute(("t", "array"));
                    // Excel writes a one-cell range as `M1`, not `M1:M1`
                    let r = if end == *p { p.a1() } else { format!("{}:{}", p.a1(), end.a1()) };
                    fe.push_attribute(("ref", r.as_str()));
                }
                if let Some(r) = &dyn_ref {
                    fe.push_attribute(("t", "array"));
                    fe.push_attribute(("ref", r.as_str()));
                }
                w.write_event(Event::Start(fe)).unwrap();
                w.write_event(Event::Text(BytesText::new(&book::xlfn::add(f)))).unwrap();
                w.write_event(Event::End(BytesEnd::new("f"))).unwrap();
            }
            // (an empty text is a value too, and without `v` the cell would have none)
            if !text.is_empty() || ty == "str" {
                w.write_event(Event::Start(BytesStart::new("v"))).unwrap();
                w.write_event(Event::Text(BytesText::new(&text))).unwrap();
                w.write_event(Event::End(BytesEnd::new("v"))).unwrap();
            }
            w.write_event(Event::End(BytesEnd::new("c"))).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("row"))).unwrap();
    }
    w.write_event(Event::End(BytesEnd::new("sheetData"))).unwrap();
}

/// What follows the cells: the protection, the scenarios, the AutoFilter and the merged cells
pub(super) fn after_rows(w: &mut Out, sh: &Sheet, looks: &StylesOut) {
    // シートの保護(パスワード無し。効き目はアプリが守る)。
    // 作法どおり sheetData の直後・mergeCells の前
    if sh.protected {
        let mut pr = BytesStart::new("sheetProtection");
        pr.push_attribute(("sheet", "1"));
        pr.push_attribute(("scenarios", "1"));
        // **既定に頼らず全部書く。** 属性ごとに既定の向きが違うので、
        // 省くと読み手によって解釈が割れる
        let a = &sh.protect_allow;
        let d = |allow: bool| if allow { "0" } else { "1" };
        if let Some(key) = &sh.protect_key {
            for (n, v) in &key.xlsx {
                pr.push_attribute((n.as_str(), v.as_str()));
            }
        }
        for (k, v) in [
            ("selectLockedCells", a.select_locked),
            ("selectUnlockedCells", a.select_unlocked),
            ("formatCells", a.format_cells),
            ("formatColumns", a.format_cols),
            ("formatRows", a.format_rows),
            ("insertColumns", a.insert_cols),
            ("insertRows", a.insert_rows),
            ("insertHyperlinks", a.insert_links),
            ("deleteColumns", a.delete_cols),
            ("deleteRows", a.delete_rows),
            ("sort", a.sort),
            ("autoFilter", a.autofilter),
            ("pivotTables", a.pivot),
            ("objects", a.objects),
        ] {
            pr.push_attribute((k, d(v)));
        }
        w.write_event(Event::Empty(pr)).unwrap();
    }
    // **範囲ごとの保護**(2026-08-30)。作法どおり sheetProtection の
    // 直後です。The password hash of a range is written as the file had it
    if !sh.protect_ranges.is_empty() {
        w.write_event(Event::Start(BytesStart::new("protectedRanges"))).unwrap();
        for (the_name, range_of) in &sh.protect_ranges {
            let mut r = BytesStart::new("protectedRange");
            r.push_attribute(("sqref", range_of.as_str()));
            r.push_attribute(("name", the_name.as_str()));
            // The password and owners the file gave the range stay as written (18.3.1.79)
            if let Some(k) = sh.protect_range_keys.get(the_name) {
                for (a, v) in k {
                    r.push_attribute((a.as_str(), v.as_str()));
                }
            }
            w.write_event(Event::Empty(r)).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("protectedRanges"))).unwrap();
    }
    // シナリオ。**作法どおり sheetProtection の後・mergeCells の前**。
    // `current` と `show` は「いま出しているのはどれか」で、こちらは
    // シナリオを当てても覚えないので 0 のままにします
    if !sh.scenarios.is_empty() {
        let mut sc = BytesStart::new("scenarios");
        sc.push_attribute(("current", "0"));
        sc.push_attribute(("show", "0"));
        w.write_event(Event::Start(sc)).unwrap();
        for s2 in &sh.scenarios {
            let mut e = BytesStart::new("scenario");
            e.push_attribute(("name", s2.name.as_str()));
            e.push_attribute(("locked", "0"));
            e.push_attribute(("count", s2.cells.len().to_string().as_str()));
            if !s2.comment.is_empty() {
                e.push_attribute(("comment", s2.comment.as_str()));
            }
            w.write_event(Event::Start(e)).unwrap();
            for (p, v) in &s2.cells {
                let mut c = BytesStart::new("inputCells");
                c.push_attribute(("r", p.a1().as_str()));
                c.push_attribute(("val", v.as_str()));
                w.write_event(Event::Empty(c)).unwrap();
            }
            w.write_event(Event::End(BytesEnd::new("scenario"))).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("scenarios"))).unwrap();
    }
    // The sheet's AutoFilter, after the scenarios and before mergeCells (ECMA-376 18.3.1.99)
    if let Some(f) = &sh.filter {
        use std::io::Write;
        let xml = auto_filter_xml(f, &looks.dxf_list, looks.dxf_off, false);
        w.get_mut().write_all(xml.as_bytes()).unwrap();
        if let Some(st) = &f.sort {
            w.get_mut().write_all(sort_state_xml(st).as_bytes()).unwrap();
        }
    }
    // dataConsolidate (18.3.1.29) follows the filter and the sort state
    if let Some(d) = &sh.data_consolidate {
        w.get_mut().write_all(d.as_bytes()).unwrap();
    }
    // 結合を返す。読めたのに書かないと、開いて保存しただけで帳票が壊れる
    if !sh.merges.is_empty() {
        let mut mc = BytesStart::new("mergeCells");
        mc.push_attribute(("count", sh.merges.len().to_string().as_str()));
        w.write_event(Event::Start(mc)).unwrap();
        for (a, b) in &sh.merges {
            let mut m = BytesStart::new("mergeCell");
            m.push_attribute(("ref", format!("{}:{}", a.a1(), b.a1()).as_str()));
            w.write_event(Event::Empty(m)).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("mergeCells"))).unwrap();
    }
}

/// The conditional formats. The parts that only the newer `x14` namespace has go to `x14_ext`
pub(super) fn conditional(body: &mut String, x14_ext: &mut String, sh: &Sheet, looks: &StylesOut, theme: &[String]) {
    let StylesOut { dxf_list, .. } = looks;
    let dxf_off = looks.dxf_off;
    // 条件付き書式(schema では mergeCells の後・hyperlinks の前)
    if !sh.cond.is_empty() || !sh.cond_raw.is_empty() || !sh.cond_x14_raw.is_empty() {
        let mut cf = String::new();
        // The `x14:cfRule`s of the data bars that have the Excel 2010 extension
        let mut x14_cf = String::new();
        for (n, r) in sh.cond.iter().enumerate() {
            let dxf = looks.reuse_dxf(&r.look).unwrap_or_else(|| {
                dxf_list.iter().position(|p| *p == r.look.dxf_part()).unwrap_or(0) + dxf_off
            });
            let (a, b) = r.range;
            let sq = if a == b {
                a.a1()
            } else {
                format!("{}:{}", a.a1(), b.a1())
            };
            use book::CondKind;
            let ea = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
            let top_left = a.a1();
            // A text in a formula is in quotes, with the quotes in it doubled
            let lit = |s: &str| ea(&format!("\"{}\"", s.replace('"', "\"\"")));
            let inner = match &r.kind {
                CondKind::Cmp(op, v) => format!(
                    r#"<cfRule type="cellIs" dxfId="{dxf}" priority="{}" operator="{}"><formula>{v}</formula></cfRule>"#,
                    n + 1, op.as_xlsx()
                ),
                CondKind::Cell(op, f) => format!(
                    r#"<cfRule type="cellIs" dxfId="{dxf}" priority="{}" operator="{}"><formula>{}</formula></cfRule>"#,
                    n + 1,
                    op.as_xlsx(),
                    book::xlfn::add(f).replace('&', "&amp;").replace('<', "&lt;")
                ),
                CondKind::Between(lo, hi, out) => format!(
                    r#"<cfRule type="cellIs" dxfId="{dxf}" priority="{}" operator="{}"><formula>{lo}</formula><formula>{hi}</formula></cfRule>"#,
                    n + 1, if *out { "notBetween" } else { "between" }
                ),
                CondKind::Text(t) => format!(
                    r#"<cfRule type="containsText" dxfId="{dxf}" priority="{}" operator="containsText" text="{}"><formula>NOT(ISERROR(SEARCH({},{top_left})))</formula></cfRule>"#,
                    n + 1,
                    ea(t),
                    lit(t)
                ),
                CondKind::Dup(false) => format!(
                    r#"<cfRule type="duplicateValues" dxfId="{dxf}" priority="{}"/>"#,
                    n + 1
                ),
                CondKind::Dup(true) => format!(
                    r#"<cfRule type="uniqueValues" dxfId="{dxf}" priority="{}"/>"#,
                    n + 1
                ),
                CondKind::More(m) => {
                    use book::CondMore as M;
                    let pri = n + 1;
                    match m {
                        M::Begins(t) => format!(
                            r#"<cfRule type="beginsWith" dxfId="{dxf}" priority="{pri}" operator="beginsWith" text="{}"><formula>LEFT({top_left},LEN({}))={}</formula></cfRule>"#,
                            ea(t), lit(t), lit(t)
                        ),
                        M::Ends(t) => format!(
                            r#"<cfRule type="endsWith" dxfId="{dxf}" priority="{pri}" operator="endsWith" text="{}"><formula>RIGHT({top_left},LEN({}))={}</formula></cfRule>"#,
                            ea(t), lit(t), lit(t)
                        ),
                        M::NotContains(t) => format!(
                            r#"<cfRule type="notContainsText" dxfId="{dxf}" priority="{pri}" operator="notContains" text="{}"><formula>ISERROR(SEARCH({},{top_left}))</formula></cfRule>"#,
                            ea(t), lit(t)
                        ),
                        M::Blanks(true) => format!(
                            r#"<cfRule type="containsBlanks" dxfId="{dxf}" priority="{pri}"><formula>LEN(TRIM({top_left}))=0</formula></cfRule>"#
                        ),
                        M::Blanks(false) => format!(
                            r#"<cfRule type="notContainsBlanks" dxfId="{dxf}" priority="{pri}"><formula>LEN(TRIM({top_left}))&gt;0</formula></cfRule>"#
                        ),
                        M::Errors(true) => format!(
                            r#"<cfRule type="containsErrors" dxfId="{dxf}" priority="{pri}"><formula>ISERROR({top_left})</formula></cfRule>"#
                        ),
                        M::Errors(false) => format!(
                            r#"<cfRule type="notContainsErrors" dxfId="{dxf}" priority="{pri}"><formula>NOT(ISERROR({top_left}))</formula></cfRule>"#
                        ),
                        M::Period(p) => format!(
                            r#"<cfRule type="timePeriod" dxfId="{dxf}" priority="{pri}" timePeriod="{}"><formula>{}</formula></cfRule>"#,
                            p.as_xlsx(),
                            ea(&p.formula(&top_left))
                        ),
                        M::TopPercent(k, bottom) => format!(
                            r#"<cfRule type="top10" dxfId="{dxf}" priority="{pri}" percent="1"{} rank="{k}"/>"#,
                            if *bottom { r#" bottom="1""# } else { "" }
                        ),
                        M::AvgEx { below, equal, std } => format!(
                            r#"<cfRule type="aboveAverage" dxfId="{dxf}" priority="{pri}"{}{}{}/>"#,
                            if *below { r#" aboveAverage="0""# } else { "" },
                            if *equal { r#" equalAverage="1""# } else { "" },
                            if *std > 0 { format!(r#" stdDev="{std}""#) } else { String::new() }
                        ),
                    }
                }
                CondKind::Top(k, bottom) => format!(
                    r#"<cfRule type="top10" dxfId="{dxf}" priority="{}" rank="{k}"{}/>"#,
                    n + 1,
                    if *bottom { r#" bottom="1""# } else { "" }
                ),
                CondKind::Avg(below) => format!(
                    r#"<cfRule type="aboveAverage" dxfId="{dxf}" priority="{}"{}/>"#,
                    n + 1,
                    if *below { r#" aboveAverage="0""# } else { "" }
                ),
                // バー/スケール/アイコンは dxf を使わない(色は中身に持つ)
                CondKind::Bar(_) | CondKind::Scale(..) | CondKind::Graded(..) | CondKind::Icons(_) => {
                    let (base, vos) = match &r.kind {
                        CondKind::Graded(b, v) => ((**b).clone(), v.clone()),
                        k => (k.clone(), k.default_vos()),
                    };
                    let vo: String = vos
                        .iter()
                        .map(|v| match v.kind {
                            book::CondVoKind::Min | book::CondVoKind::Max => format!(r#"<cfvo type="{}"/>"#, v.kind.as_xlsx()),
                            _ => format!(
                                r#"<cfvo type="{}" val="{}"{}/>"#,
                                v.kind.as_xlsx(),
                                v.val.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;"),
                                if v.gte { "" } else { r#" gte="0""# }
                            ),
                        })
                        .collect();
                    // A colour that was a theme colour in the file is one again
                    let col = |c: &str| -> String {
                        match sh.theme_colors.get(c).and_then(|t| t.strip_prefix("theme:")).and_then(|t| t.split_once(':')) {
                            Some((i, "")) => format!(r#"<color theme="{i}"/>"#),
                            Some((i, tint)) => format!(r#"<color theme="{i}" tint="{tint}"/>"#),
                            None => format!(r#"<color rgb="FF{c}"/>"#),
                        }
                    };
                    match base {
                        CondKind::Scale(lo, mid, hi) => {
                            let cols = match mid {
                                Some(m) => format!("{}{}{}", col(&lo), col(&m), col(&hi)),
                                None => format!("{}{}", col(&lo), col(&hi)),
                            };
                            format!(r#"<cfRule type="colorScale" priority="{}"><colorScale>{vo}{cols}</colorScale></cfRule>"#, n + 1)
                        }
                        CondKind::Bar(color) => {
                            let o = &r.look.opts;
                            let mut at = String::new();
                            if let Some(v) = o.min_len {
                                at.push_str(&format!(r#" minLength="{v}""#));
                            }
                            if let Some(v) = o.max_len {
                                at.push_str(&format!(r#" maxLength="{v}""#));
                            }
                            if o.hide_value {
                                at.push_str(r#" showValue="0""#);
                            }
                            // The Excel 2010 extension, named by a GUID (MS-XLSX x14:dataBar)
                            let ext = match &o.bar {
                                Some(b) => {
                                    let id = format!("{{00000000-0000-4000-8000-{:012X}}}", n + 1);
                                    x14_cf.push_str(&x14_data_bar(&id, &sq, o, b, &vos));
                                    format!(r#"<extLst><ext uri="{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}" xmlns:x14="{X14_NS}"><x14:id>{id}</x14:id></ext></extLst>"#)
                                }
                                None => String::new(),
                            };
                            format!(
                                r#"<cfRule type="dataBar" priority="{}"><dataBar{at}>{vo}{}</dataBar>{ext}</cfRule>"#,
                                n + 1,
                                col(&color)
                            )
                        }
                        CondKind::Icons(name) => {
                            let o = &r.look.opts;
                            let mut at = String::new();
                            if o.hide_value {
                                at.push_str(r#" showValue="0""#);
                            }
                            if o.not_percent {
                                at.push_str(r#" percent="0""#);
                            }
                            if o.reverse {
                                at.push_str(r#" reverse="1""#);
                            }
                            format!(
                                r#"<cfRule type="iconSet" priority="{}"><iconSet iconSet="{name}"{at}>{vo}</iconSet></cfRule>"#,
                                n + 1
                            )
                        }
                        _ => String::new(),
                    }
                }
                // 数式で指定。**持っている原文をそのまま返す** —
                // 画面で解くときにずらした式は、間違っても書かない
                CondKind::Formula(f) => format!(
                    r#"<cfRule type="expression" dxfId="{dxf}" priority="{}"><formula>{}</formula></cfRule>"#,
                    n + 1,
                    book::xlfn::add(f).replace('&', "&amp;").replace('<', "&lt;")
                ),
            };
            // `stopIfTrue` is an attribute of the rule (18.3.1.10). The Excel 2010 extension
            // that is kept as it was read is named by its GUID, inside the rule
            let mut inner = inner;
            if r.look.opts.stop {
                inner = inner.replacen("<cfRule ", r#"<cfRule stopIfTrue="1" "#, 1);
            }
            if x14_cond::is_x14(r) {
                x14_cf.push_str(&x14_cond::rule(&inner, r, &sq, n + 1, theme));
                continue;
            }
            if let (Some(id), false) = (&r.look.opts.x14_id, inner.contains("<extLst>")) {
                let ext = format!(r#"<extLst><ext uri="{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}" xmlns:x14="{X14_NS}"><x14:id>{id}</x14:id></ext></extLst>"#);
                inner = match inner.strip_suffix("</cfRule>") {
                    Some(h) => format!("{h}{ext}</cfRule>"),
                    None => match inner.strip_suffix("/>") {
                        Some(h) => format!("{h}>{ext}</cfRule>"),
                        None => inner,
                    },
                };
            }
            cf.push_str(&format!(
                r#"<conditionalFormatting sqref="{sq}">{inner}</conditionalFormatting>"#
            ));
        }
        // The rules the model does not hold, as the file wrote them. Their priorities
        // follow the ones above (a number is not used twice)
        for (k, raw) in sh.cond_raw.iter().enumerate() {
            let mut t = raw.clone();
            if let Some(a) = t.find(" priority=\"") {
                if let Some(z) = t[a + 11..].find('"') {
                    t.replace_range(a + 11..a + 11 + z, &(sh.cond.len() + k + 1).to_string());
                }
            }
            cf.push_str(&t);
        }
        // The extensions kept as written: one named by a rule goes while that rule is there
        for (link, raw) in &sh.cond_x14_raw {
            let on = match link {
                Some(id) => sh.cond.iter().any(|c| c.look.opts.x14_id.as_deref() == Some(id.as_str())),
                None => true,
            };
            if on {
                x14_cf.push_str(raw);
            }
        }
        if let Some(pos) = body.rfind("</worksheet>") {
            body.insert_str(pos, &cf);
        }
        if !x14_cf.is_empty() {
            *x14_ext = format!(
                r#"<ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="{X14_NS}" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:conditionalFormattings>{x14_cf}</x14:conditionalFormattings></ext>"#
            );
        }
    }
}

/// The data validation rules
pub(super) fn validations(body: &mut String, sh: &Sheet) {
    // データの入力規則(schema では conditionalFormatting の後・hyperlinks の前)
    if !sh.validations.is_empty() {
        // 属性は " も守る(文言が入るため)。本文は & と < だけ
        let ea = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
        let et = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;");
        let mut dv = format!(r#"<dataValidations count="{}""#, sh.validations.len());
        for (k, v) in &sh.dv_window {
            dv.push_str(&format!(r#" {k}="{v}""#));
        }
        dv.push('>');
        for v in &sh.validations {
            let (a, b) = v.range;
            let sq = if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) };
            let mut attrs = String::new();
            if !v.kind.is_empty() {
                attrs.push_str(&format!(r#" type="{}""#, ea(&v.kind)));
            }
            if !v.op.is_empty() {
                attrs.push_str(&format!(r#" operator="{}""#, ea(&v.op)));
            }
            if let Some((style, t, m)) = &v.error_msg {
                attrs.push_str(&format!(
                    r#" errorStyle="{}" errorTitle="{}" error="{}""#,
                    ea(style), ea(t), ea(m)
                ));
            }
            if let Some((t, m)) = &v.input_msg {
                attrs.push_str(&format!(
                    r#" promptTitle="{}" prompt="{}""#,
                    ea(t), ea(m)
                ));
            }
            if v.hide_arrow {
                attrs.push_str(r#" showDropDown="1""#);
            }
            let extra = sh.dv_extra.get(&v.range);
            let ex = |k: &str| extra.and_then(|x| x.iter().find(|(a, _)| a == k)).map(|(_, b)| b.as_str());
            if let Some(x) = ex("imeMode") {
                attrs.push_str(&format!(r#" imeMode="{x}""#));
            }
            // Rules made here show both messages; a rule read keeps what the file said
            let (show_in, show_err) = if extra.is_some() {
                (ex("showInputMessage").unwrap_or("0"), ex("showErrorMessage").unwrap_or("0"))
            } else {
                ("1", "1")
            };
            let mut fs = String::new();
            if !v.formula.is_empty() {
                fs.push_str(&format!("<formula1>{}</formula1>", et(&book::xlfn::add(&v.formula))));
            }
            if !v.formula2.is_empty() {
                fs.push_str(&format!("<formula2>{}</formula2>", et(&book::xlfn::add(&v.formula2))));
            }
            dv.push_str(&format!(
                r#"<dataValidation{attrs} allowBlank="{}" showInputMessage="{show_in}" showErrorMessage="{show_err}" sqref="{sq}">{fs}</dataValidation>"#,
                if v.allow_blank { "1" } else { "0" },
            ));
        }
        dv.push_str("</dataValidations>");
        if let Some(pos) = body.rfind("</worksheet>") {
            body.insert_str(pos, &dv);
        }
    }
}

/// The hyperlinks
pub(super) fn links(body: &mut String, sh: &Sheet) {
    // ハイパーリンク(schema では mergeCells の後・印刷まわりの前)
    if !sh.links.is_empty() {
        let mut hl = String::from("<hyperlinks>");
        for (n, (p, url)) in sh.links.iter().enumerate() {
            // The attributes keep their order: ref, r:id, location, tooltip, display
            let mut tip = sh.link_tips.get(p).filter(|t| !t.is_empty())
                .map(|t| format!(r#" tooltip="{}""#, esc(t))).unwrap_or_default();
            if let Some(d) = sh.link_display.get(p).filter(|d| !d.is_empty()) {
                tip.push_str(&format!(r#" display="{}""#, esc(d)));
            }
            if let Some(loc) = url.strip_prefix('#') {
                hl.push_str(&format!(
                    r#"<hyperlink ref="{}" location="{}"{tip}/>"#, p.a1(), esc(loc)));
            } else {
                hl.push_str(&format!(
                    r#"<hyperlink ref="{}" r:id="rIdHL{}"{tip}/>"#, p.a1(), n + 1));
            }
        }
        hl.push_str("</hyperlinks>");
        if let Some(pos) = body.rfind("</worksheet>") {
            body.insert_str(pos, &hl);
        }
    }
}
