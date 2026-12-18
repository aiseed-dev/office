//! 埋めたブックから `.tmpl.adoc` を書き出して見せる(目で確かめる用)。
//!
//!     cargo run -p typeset --example tmpl_sample -- de
fn main() {
    let lang = std::env::args().nth(1).unwrap_or_else(|| "ja".into());
    typeset::font::set_default_language(&lang);
    let b = typeset::holes::filled_book();
    let t = typeset::booktmpl::from_book(&b);
    print!("{}", typeset::booktmpl::write(&t));
}
