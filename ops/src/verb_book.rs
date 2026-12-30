//! The verbs of the socket for the workbook: open, save, print, names

use crate::*;

/// `book_info`
pub(crate) fn book_info(h: &mut impl Host) -> String {
    let sheets = J::A(h.book().sheets.iter().map(|s| J::S(s.name.clone())).collect());
    format!(
        "{{\"ok\":true,\"path\":{},\"sheets\":{},\"active\":{},\"read_only_rec\":{},\"damaged\":{}}}",
        match h.path() {
            Some(p) => J::S(p.display().to_string()).to_json(),
            None => "null".into(),
        },
        sheets.to_json(),
        h.active(),
        h.book().read_only_rec,
        damaged_json(&h.damaged())
    )
}

/// `new`
pub(crate) fn new(h: &mut impl Host) -> String {
    h.settle();
    if h.dirty() {
        return err("calc に未保存の変更があります(保存するか、捨ててから)");
    }
    match h.new_book() {
        Ok(()) => "{\"ok\":true}".into(),
        Err(e) => err(&e),
    }
}

/// `open`
pub(crate) fn open(h: &mut impl Host, o: &Jobj) -> String {
    let Some(p) = o.str("path") else { return err("path がありません") };
    h.settle();
    if h.dirty() {
        return err("calc に未保存の変更があります(保存するか、捨ててから)");
    }
    match h.open(std::path::Path::new(&p)) {
        // A damaged file opens with what can be read: the caller is told which parts
        Ok(()) if h.damaged().is_empty() => "{\"ok\":true}".into(),
        Ok(()) => format!("{{\"ok\":true,\"damaged\":{}}}", damaged_json(&h.damaged())),
        Err(e) => err(&e),
    }
}

/// `save`
pub(crate) fn save(h: &mut impl Host, o: &Jobj) -> String {
    h.settle();
    match o.str("path").map(PathBuf::from).or_else(|| h.path().map(|p| p.to_path_buf())) {
        Some(p) => {
            if o.bool("overwrite").unwrap_or(false) {
                h.allow_overwrite(&p);
            }
            match h.save(p) {
                Ok(()) => "{\"ok\":true}".into(),
                Err(e) => err(&e),
            }
        }
        None => err("保存先がありません(path を渡してください)"),
    }
}

/// `to_pdf`
pub(crate) fn to_pdf(h: &mut impl Host, o: &Jobj) -> String {
    let Some(p) = o.str("path") else { return err("path がありません") };
    if o.bool("whole").unwrap_or(false) {
        h.settle();
        return match h.book_to_pdf(std::path::Path::new(&p)) {
            Ok(note) => format!("{{\"ok\":true,\"note\":{}}}", J::S(note).to_json()),
            Err(e) => err(&e),
        };
    }
    let si = match sheet_index(h, o) {
        Ok(i) => i,
        Err(e) => return e,
    };
    h.settle();
    match h.to_pdf(si, std::path::Path::new(&p)) {
        Ok(note) => format!("{{\"ok\":true,\"note\":{}}}", J::S(note).to_json()),
        Err(e) => err(&e),
    }
}

/// `print`
pub(crate) fn print(h: &mut impl Host, o: &Jobj) -> String {
    let printer = o.str("printer").filter(|s| !s.is_empty());
    let copies = o.num("copies").map(|n| n.max(1.0) as u32).unwrap_or(1);
    let whole = o.bool("whole").unwrap_or(false);
    let si = if whole {
        0
    } else {
        match sheet_index(h, o) {
            Ok(i) => i,
            Err(e) => return e,
        }
    };
    h.settle();
    let sent = paper::spool::print_with(
        &pyrun::private_tmp(),
        |p| if whole { h.book_to_pdf(p) } else { h.to_pdf(si, p) }.map(|_| ()),
        printer.as_deref(),
        copies,
        None,
    );
    match sent {
        Ok(note) => format!("{{\"ok\":true,\"note\":{}}}", J::S(note).to_json()),
        Err(e) => err(&e),
    }
}

/// `close`
pub(crate) fn close(h: &mut impl Host) -> String {
    h.settle();
    if h.dirty() {
        return err("未保存の変更があります(保存するか、捨ててから)");
    }
    match h.close_book() {
        Ok(()) => "{\"ok\":true}".into(),
        Err(e) => err(&e),
    }
}

/// `read_only_rec`
pub(crate) fn read_only_rec(h: &mut impl Host, o: &Jobj) -> String {
    let on = o.bool("on").unwrap_or(true);
    h.settle();
    h.mark_once();
    h.book_mut().read_only_rec = on;
    h.mark_dirty();
    format!("{{\"ok\":true,\"on\":{on}}}")
}

/// `names`
pub(crate) fn names(h: &mut impl Host) -> String {
    let items: Vec<J> = h
        .book()
        .sheets
        .iter()
        .flat_map(|s| {
            s.names.iter().map(|d| {
                let (n, r) = (&d.name, &d.range);
                J::A(vec![J::S(s.name.clone()), J::S(n.clone()), J::S(r.clone())])
            })
        })
        .collect();
    format!("{{\"ok\":true,\"names\":{}}}", J::A(items).to_json())
}

/// `define_name`
pub(crate) fn define_name(h: &mut impl Host, o: &Jobj) -> String {
    let Some(name) = o.str("name") else { return err("name がありません") };
    if name.is_empty() || name.contains([' ', '!', ':']) {
        return err(&format!("名前に空白・! ・: は使えない: {name:?}"));
    }
    let (si, a, b_) = match target(h, o) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let reference =
        if a == b_ { a.a1() } else { format!("{}:{}", a.a1(), b_.a1()) };
    h.settle();
    h.mark_once();
    for s in h.book_mut().sheets.iter_mut() {
        s.names.retain(|d| d.name != name);
    }
    h.book_mut().sheets[si].names.push(book::DefinedName::new(name, reference));
    book::calc::recalc_book(h.book_mut(), si);
    h.mark_dirty();
    "{\"ok\":true}".into()
}

/// `delete_name`
pub(crate) fn delete_name(h: &mut impl Host, o: &Jobj) -> String {
    let Some(name) = o.str("name") else { return err("name がありません") };
    h.settle();
    h.mark_once();
    let mut removed = false;
    for s in h.book_mut().sheets.iter_mut() {
        let before = s.names.len();
        s.names.retain(|d| d.name != name);
        removed |= s.names.len() != before;
    }
    if removed {
        let si = h.active();
        book::calc::recalc_book(h.book_mut(), si);
        h.mark_dirty();
    }
    format!("{{\"ok\":true,\"removed\":{removed}}}")
}
