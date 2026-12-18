//! adoc を HTML にして見る
fn main() {
    let p = std::env::args().nth(1).expect("adoc");
    let src = std::fs::read_to_string(&p).unwrap();
    let (doc, _) = typeset::adoc::parse_full(&src).unwrap();
    let th = typeset::theme::default_theme();
    let c = typeset::theme::compose(&doc, &th);
    println!("{}", typeset::html_write::body(&c));
}
