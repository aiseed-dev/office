//! The verbs of the socket for cells: values, formulas, notes, links, readings, rows and columns

use crate::*;

/// `get`
pub(crate) fn get(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let sh = &h.book().sheets[si];
    let mut rows: Vec<J> = Vec::new();
    for r in a.row..=b.row {
        let mut cols: Vec<J> = Vec::new();
        for c in a.col..=b.col {
            cols.push(match sh.value(book::Pos::new(r, c)) {
                book::Value::Number(n) => J::N(n),
                book::Value::Bool(x) => J::B(x),
                book::Value::Empty => J::Null,
                // A moment with a zone goes as a marked string, the same
                // one Python cell functions return (`\x1d<unix>[<zone>]`);
                // officework.app.sheet turns it into an aware datetime
                book::Value::Zoned { unix, zone, .. } => J::S(format!("\u{1d}{unix}[{zone}]")),
                v => J::S(v.display()),
            });
        }
        rows.push(J::A(cols));
    }
    format!("{{\"ok\":true,\"values\":{}}}", J::A(rows).to_json())
}

/// `get_formula`
pub(crate) fn get_formula(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let sh = &h.book().sheets[si];
    let mut rows: Vec<J> = Vec::new();
    for r in a.row..=b.row {
        let mut cols: Vec<J> = Vec::new();
        for c in a.col..=b.col {
            cols.push(
                match sh.get(book::Pos::new(r, c)).and_then(|x| x.formula.clone()) {
                    Some(f) => J::S(format!("={f}")),
                    None => J::Null,
                },
            );
        }
        rows.push(J::A(cols));
    }
    format!("{{\"ok\":true,\"formulas\":{}}}", J::A(rows).to_json())
}

/// `set`
pub(crate) fn set(h: &mut impl Host, o: &Jobj) -> String {
    let Some(a1) = o.str("a1") else { return err("a1 がありません") };
    let Some(origin) = book::Pos::parse(a1.split(':').next().unwrap_or(&a1)) else {
        return err("a1 が読めません");
    };
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let Some(grid) = o.grid("values") else { return err("values がありません") };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    h.settle();
    // A large table takes the values together or not at all, with the reason when a
    // value does not fit its column
    if h.book().sheets[si].is_data() {
        let mut items: Vec<(book::Pos, book::Cell)> = Vec::new();
        for (dr, row) in grid.iter().enumerate() {
            for (dc, v) in row.iter().enumerate() {
                let p = book::Pos::new(origin.row + dr as u32, origin.col + dc as u32);
                let mut cell = match v {
                    J::Null => book::Cell::input(""),
                    J::N(x) => book::Cell::input(&J::N(*x).to_json()),
                    J::B(x) => book::Cell::input(if *x { "TRUE" } else { "FALSE" }),
                    J::S(s) => book::Cell::input(s),
                    J::A(_) => return err("values の入れ子が深すぎます"),
                };
                // A header takes the text it is given, as a name
                if p.row == 0 && cell.formula.is_none() && !cell.value.is_empty() {
                    cell.value = book::Value::Text(cell.value.display());
                }
                items.push((p, cell));
            }
        }
        let n = items.len();
        // Judged first, so a refusal leaves no undo point; the point goes before the change
        let judged: Vec<(book::Pos, &book::Cell)> = items.iter().map(|(p, c)| (*p, c)).collect();
        if let Err(why) = h.book().sheets[si].check_put(&judged) {
            return err(&why);
        }
        h.mark_once();
        if let Err(why) = h.book_mut().sheets[si].put_all(items) {
            return err(&why);
        }
        book::calc::recalc_all(h.book_mut());
        h.mark_dirty();
        h.wrote(n);
        return format!("{{\"ok\":true,\"cells\":{n}}}");
    }
    h.mark_once();
    let mut n = 0usize;
    let mut written: Vec<book::Pos> = Vec::new();
    for (dr, row) in grid.iter().enumerate() {
        for (dc, v) in row.iter().enumerate() {
            let p = book::Pos::new(origin.row + dr as u32, origin.col + dc as u32);
            let sh = &mut h.book_mut().sheets[si];
            let fmt = sh.get(p).map(|c| c.fmt.clone()).unwrap_or_default();
            let mut cell = match v {
                J::Null => book::Cell::input(""),
                J::N(x) => book::Cell::input(&J::N(*x).to_json()),
                J::B(x) => book::Cell::input(if *x { "TRUE" } else { "FALSE" }),
                J::S(s) => book::Cell::input(s),
                J::A(_) => return err("values の入れ子が深すぎます"),
            };
            cell.fmt = fmt; // 書式は据え置く(打ち直しと同じ作法)
            sh.set(p, cell);
            written.push(p);
            n += 1;
        }
    }
    // 見出しを書いたら行を広げる(手で打ったときと同じ扱い)は
    // アプリの後片づけ — いま出ているシートのときだけ、等の判断ごと
    h.after_write(si, &written);
    book::calc::recalc_book(h.book_mut(), si);
    h.mark_dirty();
    h.wrote(n);
    format!("{{\"ok\":true,\"cells\":{n}}}")
}

/// `expand`
pub(crate) fn expand(h: &mut impl Host, o: &Jobj) -> String {
    let Some(a1) = o.str("a1") else { return err("a1 がありません") };
    let Some(p) = book::Pos::parse(&a1) else { return err("a1 が読めません") };
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let sh = &h.book().sheets[si];
    let filled = |r: u32, c: u32| !sh.value(book::Pos::new(r, c)).is_empty();
    let mut hh = 0u32;
    while filled(p.row + hh, p.col) {
        hh += 1;
    }
    let mut w = 0u32;
    while filled(p.row, p.col + w) {
        w += 1;
    }
    format!("{{\"ok\":true,\"rows\":{},\"cols\":{}}}", hh.max(1), w.max(1))
}

/// `note`
pub(crate) fn note(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, _) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    if !o.has("text") {
        let t = h.book().sheets[si].comments.get(&a).cloned();
        return format!(
            "{{\"ok\":true,\"text\":{}}}",
            match t {
                Some(v) => J::S(v.flatten()).to_json(),
                None => "null".into(),
            }
        );
    }
    if h.book().sheets[si].is_data() {
        return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
    }
    h.settle();
    h.mark_once();
    let sh = &mut h.book_mut().sheets[si];
    match o.str("text").filter(|v| !v.is_empty()) {
        Some(v) => {
            sh.comments.insert(a, v.into());
        }
        None => {
            sh.comments.remove(&a);
        }
    }
    h.mark_dirty();
    "{\"ok\":true}".into()
}

/// `hyperlink`
pub(crate) fn hyperlink(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, _) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    if !o.has("url") {
        let t = h.book().sheets[si].links.get(&a).cloned();
        return format!(
            "{{\"ok\":true,\"url\":{}}}",
            match t {
                Some(v) => J::S(v).to_json(),
                None => "null".into(),
            }
        );
    }
    if h.book().sheets[si].is_data() {
        return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
    }
    h.settle();
    h.mark_once();
    let sh = &mut h.book_mut().sheets[si];
    match o.str("url").filter(|v| !v.is_empty()) {
        Some(v) => {
            sh.links.insert(a, v);
        }
        None => {
            sh.links.remove(&a);
        }
    }
    h.mark_dirty();
    "{\"ok\":true}".into()
}

/// `phonetic`
pub(crate) fn phonetic(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let keys = [
        "reading", "readings", "visible", "kind", "align", "font_name", "font_size",
        "font_bold", "font_italic", "font_color", "font_default",
    ];
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    if h.book().sheets[si].is_data() {
        return err("大きな表のシートでは使えません(セルごとの書式・結合・コメントがありません)");
    }
    if !keys.iter().any(|k| o.has(k)) {
        let sh = &h.book().sheets[si];
        let mut rows = Vec::new();
        for r in a.row..=b.row {
            let mut row = Vec::new();
            for c in a.col..=b.col {
                row.push(match sh.phonetic_state(book::Pos::new(r, c)) {
                    None => J::Null,
                    Some(st) => {
                        let f = st.look.font.as_ref();
                        J::A(vec![
                            st.reading.map_or(J::Null, J::S),
                            J::B(st.visible),
                            J::S(st.look.kind.name().into()),
                            J::S(st.look.align.name().into()),
                            f.and_then(|f| f.name.clone()).map_or(J::Null, J::S),
                            f.and_then(|f| f.size_pt).map_or(J::Null, |x| J::N(x as f64)),
                            J::B(f.is_some_and(|f| f.bold)),
                            J::B(f.is_some_and(|f| f.italic)),
                            f.and_then(|f| f.color.clone()).map_or(J::Null, J::S),
                        ])
                    }
                });
            }
            rows.push(J::A(row));
        }
        return format!("{{\"ok\":true,\"cells\":{}}}", J::A(rows).to_json());
    }
    let mut ch = book::PhoneticChange::default();
    if o.has("reading") {
        ch.reading = Some(o.str("reading"));
    }
    if o.has("visible") {
        ch.visible = o.bool("visible");
    }
    if let Some(k) = o.str("kind") {
        match book::PhoneticType::from_name(&k) {
            Some(k) => ch.kind = Some(k),
            None => return err(&format!("kind「{k}」は使えません(hiragana, katakana, katakana_half, no_conversion)")),
        }
    }
    if let Some(k) = o.str("align") {
        match book::GuideAlign::from_name(&k) {
            Some(k) => ch.align = Some(k),
            None => return err(&format!("align「{k}」は使えません(no_control, left, center, distributed)")),
        }
    }
    if o.bool("font_default") == Some(true) {
        ch.font = Some(None);
    } else if ["font_name", "font_size", "font_bold", "font_italic", "font_color"].iter().any(|k| o.has(k)) {
        // The parts that are not named stay as they are
        let sh = &h.book().sheets[si];
        let mut f = book::phonetic_look_of(sh, a).font.unwrap_or_default();
        if o.has("font_name") {
            f.name = o.str("font_name");
        }
        if o.has("font_size") {
            f.size_pt = o.num("font_size").map(|x| x as f32);
        }
        if o.has("font_bold") {
            f.bold = o.bool("font_bold").unwrap_or(false);
        }
        if o.has("font_italic") {
            f.italic = o.bool("font_italic").unwrap_or(false);
        }
        if o.has("font_color") {
            f.color = o.str("font_color");
        }
        ch.font = Some(Some(f));
    }
    let readings = o.grid("readings");
    h.settle();
    h.mark_once();
    let sh = &mut h.book_mut().sheets[si];
    let (mut done, mut no_reading) = (0usize, 0usize);
    for r in a.row..=b.row {
        for c in a.col..=b.col {
            let mut one = ch.clone();
            if let Some(g) = &readings {
                one.reading = match g.get((r - a.row) as usize).and_then(|row| row.get((c - a.col) as usize)) {
                    Some(J::S(t)) => Some(Some(t.clone())),
                    Some(J::Null) => Some(None),
                    _ => None,
                };
            }
            match sh.change_phonetic(book::Pos::new(r, c), &one) {
                Ok(()) => done += 1,
                Err(book::PhoneticSkip::NoReading) => no_reading += 1,
                Err(book::PhoneticSkip::NotText) => {}
            }
        }
    }
    if done == 0 && no_reading > 0 {
        return err("ふりがなの読みがありません(先に読みを入れるか、set_phonetic で辞書の読みを付けてください)");
    }
    if done == 0 {
        return err("文字列のセルがありません");
    }
    h.mark_dirty();
    format!("{{\"ok\":true,\"changed\":{done},\"skipped\":{no_reading}}}")
}

/// `set_phonetic`
pub(crate) fn set_phonetic(h: &mut impl Host, o: &Jobj) -> String {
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
    let show = o.bool("show").unwrap_or(false);
    let overwrite = o.bool("overwrite").unwrap_or(true);
    h.settle();
    h.mark_once();
    let sh = &mut h.book_mut().sheets[si];
    let (mut done, mut skipped) = (0usize, 0usize);
    for r in a.row..=b.row {
        for c in a.col..=b.col {
            let p = book::Pos::new(r, c);
            let Some(st) = sh.phonetic_state(p) else { continue };
            if st.reading.is_some() && !overwrite {
                skipped += 1;
                continue;
            }
            let text = match sh.get(p).map(|c| &c.value) {
                Some(book::Value::Text(t)) => t.clone(),
                _ => continue,
            };
            let Some((reading, complete)) = lang::ja::yomi::katakana_reading(&text) else {
                return err("読みの辞書が入っていません(officework-yomi を入れるか、OFFICEWORK_YOMI で辞書のファイルを指してください)");
            };
            let same = lang::ja::yomi::kata_to_hira(&reading) == lang::ja::yomi::kata_to_hira(&text);
            if !complete || same {
                skipped += 1;
                continue;
            }
            let ch = book::PhoneticChange {
                reading: Some(Some(reading)),
                visible: show.then_some(true),
                ..Default::default()
            };
            if sh.change_phonetic(p, &ch).is_ok() {
                done += 1;
            }
        }
    }
    h.mark_dirty();
    format!("{{\"ok\":true,\"set\":{done},\"skipped\":{skipped}}}")
}

/// `group`
pub(crate) fn group(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let rows = o.str("axis").as_deref() != Some("columns");
    let level = o.num("level").unwrap_or(1.0).clamp(0.0, 7.0) as u8;
    let hidden = o.bool("hidden").unwrap_or(false);
    h.settle();
    h.mark_once();
    let sh = &mut h.book_mut().sheets[si];
    let range: Vec<u32> = if rows {
        (a.row..=b.row).collect()
    } else {
        (a.col..=b.col).collect()
    };
    for k in range {
        let (outline, hid) = if rows {
            (&mut sh.row_outline, &mut sh.row_hidden)
        } else {
            (&mut sh.col_outline, &mut sh.col_hidden)
        };
        if level == 0 {
            outline.remove(&k);
            hid.remove(&k);
        } else {
            outline.insert(k, level);
            if hidden {
                hid.insert(k);
            } else {
                hid.remove(&k);
            }
        }
    }
    h.mark_dirty();
    "{\"ok\":true}".into()
}

/// `move_range`
pub(crate) fn move_range(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    let dr = o.num("rows").unwrap_or(0.0) as i64;
    let dc = o.num("cols").unwrap_or(0.0) as i64;
    if a.row as i64 + dr < 0 || a.col as i64 + dc < 0 {
        return err("紙の外(0行・0列より上)へは動かせません");
    }
    let translate = o.bool("translate").unwrap_or(false);
    h.settle();
    h.mark_once();
    let n = h.book_mut().sheets[si].move_range(a, b, dr, dc, translate);
    book::calc::recalc_book(h.book_mut(), si);
    h.mark_dirty();
    format!("{{\"ok\":true,\"cells\":{n}}}")
}

/// `insert_rows`, `delete_rows`, `insert_cols`, `delete_cols`
pub(crate) fn insert_rows(h: &mut impl Host, o: &Jobj, cmd: &str) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    // at は行なら "3"(1起点)か "A3"、列なら "C" か "C3"
    let Some(at) = o.str("at") else { return err("at がありません") };
    let rows = cmd.ends_with("rows");
    let idx = if rows {
        match at.trim().parse::<u32>() {
            Ok(n) if n >= 1 => n - 1,
            _ => match book::Pos::parse(&at) {
                Some(p) => p.row,
                None => return err(&format!("行の指し方が読めません: {at:?}")),
            },
        }
    } else {
        match book::Pos::parse(&format!("{}1", at.trim())) {
            Some(p) => p.col,
            None => match book::Pos::parse(&at) {
                Some(p) => p.col,
                None => return err(&format!("列の指し方が読めません: {at:?}")),
            },
        }
    };
    let count = o.num("count").unwrap_or(1.0).max(1.0) as u32;
    h.settle();
    // A large table has its header in row 1 and keeps at least one column
    if let Some(d) = &h.book().sheets[si].data {
        let (nr, nc) = (d.rows() as u32, d.cols() as u32);
        let why = match cmd {
            "insert_rows" if idx == 0 => Some("大きな表の 1 行目は見出しです。見出しの上には行を挿入できません"),
            "delete_rows" if idx == 0 => Some("大きな表の見出しの行は削除できません"),
            "insert_rows" if idx > nr + 1 => Some("大きな表の外です"),
            "delete_rows" if idx.saturating_add(count) > nr + 1 => Some("大きな表の外です"),
            "insert_cols" if idx > nc => Some("大きな表の外です"),
            "delete_cols" if idx.saturating_add(count) > nc => Some("大きな表の外です"),
            "delete_cols" if count >= nc => Some("最後の列は削除できません"),
            _ => None,
        };
        if let Some(w) = why {
            return err(w);
        }
    }
    h.mark_once();
    let sh = &mut h.book_mut().sheets[si];
    for _ in 0..count {
        match cmd {
            "insert_rows" => sh.insert_row(idx),
            "delete_rows" => sh.remove_row(idx),
            "insert_cols" => sh.insert_col(idx),
            _ => sh.remove_col(idx),
        }
    }
    book::calc::recalc_book(h.book_mut(), si);
    h.mark_dirty();
    format!("{{\"ok\":true,\"count\":{count}}}")
}

/// `clear`, `clear_contents`
pub(crate) fn clear(h: &mut impl Host, o: &Jobj, cmd: &str) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    let span = match o.str("a1") {
        Some(a1) => {
            let mut it = a1.split(':');
            let a = match it.next().and_then(book::Pos::parse) {
                Some(p) => p,
                None => return err("a1 が読めません"),
            };
            let b = match it.next() {
                Some(t) => match book::Pos::parse(t) {
                    Some(p) => p,
                    None => return err("a1 が読めません"),
                },
                None => a,
            };
            Some((a, b))
        }
        None => None,
    };
    h.settle();
    // On a large table the cells of the range (the whole table when no range is
    // given) become empty. The header cannot be emptied: the column needs its name.
    if let Some(d) = &h.book().sheets[si].data {
        let (nr, nc) = (d.rows() as u32 + 1, d.cols() as u32);
        let (a, b) = span.unwrap_or((book::Pos::new(0, 0), book::Pos::new(nr - 1, nc - 1)));
        let (a, b) = (
            book::Pos::new(a.row.min(b.row), a.col.min(b.col)),
            book::Pos::new(a.row.max(b.row).min(nr - 1), a.col.max(b.col).min(nc - 1)),
        );
        if a.row >= nr || a.col >= nc {
            return err("大きな表の外です");
        }
        let mut items: Vec<(book::Pos, book::Cell)> = Vec::new();
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                items.push((book::Pos::new(r, c), book::Cell::default()));
            }
        }
        let n = items.len();
        // Judged first, so a refusal leaves no undo point; the point goes before the change
        let judged: Vec<(book::Pos, &book::Cell)> = items.iter().map(|(p, c)| (*p, c)).collect();
        if let Err(why) = h.book().sheets[si].check_put(&judged) {
            return err(&why);
        }
        h.mark_once();
        if let Err(why) = h.book_mut().sheets[si].put_all(items) {
            return err(&why);
        }
        book::calc::recalc_all(h.book_mut());
        h.mark_dirty();
        h.wrote(n);
        return format!("{{\"ok\":true,\"cells\":{n}}}");
    }
    h.mark_once();
    let everything = cmd == "clear";
    let sh = &mut h.book_mut().sheets[si];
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
        if everything {
            sh.cells.remove(&p);
        } else {
            // 書式は据え置きで、値と式だけ消す(set の Null と同じ)
            let fmt = sh.get(p).map(|c| c.fmt.clone()).unwrap_or_default();
            let mut cell = book::Cell::input("");
            cell.fmt = fmt;
            sh.set(p, cell);
        }
    }
    book::calc::recalc_book(h.book_mut(), si);
    h.mark_dirty();
    h.wrote(n);
    format!("{{\"ok\":true,\"cells\":{n}}}")
}

/// `end`
pub(crate) fn end(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, _) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let Some(dir) = o.str("direction") else { return err("direction がありません") };
    let (dr, dc): (i64, i64) = match dir.as_str() {
        "up" => (-1, 0),
        "down" => (1, 0),
        "left" => (0, -1),
        "right" => (0, 1),
        _ => return err("direction は up / down / left / right"),
    };
    let sh = &h.book().sheets[si];
    let (rows, cols) = sh.extent();
    let (lim_r, lim_c) = (rows.max(1) as i64 - 1, cols.max(1) as i64 - 1);
    let inside = |r: i64, c: i64| r >= 0 && c >= 0 && r <= lim_r && c <= lim_c;
    let filled = |r: i64, c: i64| {
        inside(r, c) && !sh.value(book::Pos::new(r as u32, c as u32)).is_empty()
    };
    let (mut r, mut c) = (a.row as i64, a.col as i64);
    if filled(r, c) && filled(r + dr, c + dc) {
        // 地続きの最後まで
        while filled(r + dr, c + dc) {
            r += dr;
            c += dc;
        }
    } else {
        // 次の埋まったセルへ。無ければ使っている範囲の端
        loop {
            if !inside(r + dr, c + dc) {
                break;
            }
            r += dr;
            c += dc;
            if filled(r, c) {
                break;
            }
        }
    }
    let p = book::Pos::new(r.max(0) as u32, c.max(0) as u32);
    format!("{{\"ok\":true,\"a1\":{}}}", J::S(p.a1()).to_json())
}
