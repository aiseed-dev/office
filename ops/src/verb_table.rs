//! The verbs of the socket for tables and array formulas

use crate::*;

/// `sheet_tables`
pub(crate) fn sheet_tables(h: &mut impl Host, o: &Jobj) -> String {
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let items: Vec<J> = h.book().sheets[si]
        .tables
        .iter()
        .map(|t| {
            J::A(vec![
                J::S(t.name.clone()),
                J::S(format!("{}:{}", t.a.a1(), t.b.a1())),
            ])
        })
        .collect();
    format!("{{\"ok\":true,\"tables\":{}}}", J::A(items).to_json())
}

/// `table_style`
pub(crate) fn table_style(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let Some(what) = o.str("what").and_then(|s| typeset::tabledesign::Deco::from_name(&s))
    else {
        return err("what は header / band_row / band_col / first_col / last_col のどれか");
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    let on = o.bool("on").unwrap_or(true);
    h.settle();
    h.mark_once();
    let n = typeset::tabledesign::deco(&mut h.book_mut().sheets[si], a, b, what, on);
    h.mark_dirty();
    h.wrote(n);
    format!("{{\"ok\":true,\"cells\":{n}}}")
}

/// `table_total`
pub(crate) fn table_total(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    if h.book().sheets[si].protected {
        return err("シートが保護されています");
    }
    if typeset::tabledesign::below_used(&h.book().sheets[si], a, b) {
        return err("すぐ下の行に中身があります(空けてから — 黙って上書きしません)");
    }
    h.settle();
    h.mark_once();
    let n = typeset::tabledesign::add_total_row(&mut h.book_mut().sheets[si], a, b);
    h.mark_dirty();
    h.wrote(n);
    format!("{{\"ok\":true,\"cells\":{n}}}")
}

/// `table_to_range`
pub(crate) fn table_to_range(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, _b) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    h.settle();
    h.mark_once();
    match typeset::tabledesign::to_range(&mut h.book_mut().sheets[si], a) {
        None => err("そこに表はありません"),
        Some(name) => {
            h.mark_dirty();
            format!("{{\"ok\":true,\"name\":{}}}", J::S(name).to_json())
        }
    }
}

/// `array_info`
pub(crate) fn array_info(h: &mut impl Host, o: &Jobj) -> String {
    let (si, a, _) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let sh = &h.book().sheets[si];
    match sh.cse.get(&a) {
        Some((rows, cols)) => {
            let f = sh
                .get(a)
                .and_then(|c| c.formula.clone())
                .map(|f| format!("={f}"))
                .unwrap_or_default();
            format!(
                "{{\"ok\":true,\"has_array\":true,\"formula\":{},\"rows\":{rows},\"cols\":{cols}}}",
                J::S(f).to_json()
            )
        }
        None => "{\"ok\":true,\"has_array\":false}".into(),
    }
}
