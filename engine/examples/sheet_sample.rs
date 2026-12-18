//! 埋めたブックから `.sheet.adoc` を書き出して見せる(目で確かめる用)。
fn main() {
    print!("{}", typeset::book_adoc::write(&typeset::holes::filled_book()));
}
