//! Text to Columns: cutting one line of text into fields at the delimiters the window has
//! checked, the way Euro-Office's `asc_TextImport` does with its delimiter check boxes and the
//! text qualifier.

/// Cuts `text` at every character of `delims`. A field that starts with the `qualifier` runs to
/// the next qualifier, so the delimiters inside it do not cut it, and two qualifiers in a row
/// inside it make one. Nothing is cut when `delims` is empty. Consecutive delimiters give an
/// empty field between them.
pub fn split_fields(text: &str, delims: &[char], qualifier: Option<char>) -> Vec<String> {
    if delims.is_empty() {
        return vec![text.to_string()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut it = text.chars().peekable();
    let mut at_start = true;
    while let Some(c) = it.next() {
        if at_start && Some(c) == qualifier {
            // A quoted field
            let q = c;
            loop {
                match it.next() {
                    Some(x) if x == q => {
                        if it.peek() == Some(&q) {
                            cur.push(q);
                            it.next();
                        } else {
                            break;
                        }
                    }
                    Some(x) => cur.push(x),
                    None => break,
                }
            }
            at_start = false;
            continue;
        }
        if delims.contains(&c) {
            out.push(std::mem::take(&mut cur));
            at_start = true;
            continue;
        }
        at_start = false;
        cur.push(c);
    }
    out.push(cur);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str, d: &str, q: Option<char>) -> Vec<String> {
        split_fields(t, &d.chars().collect::<Vec<_>>(), q)
    }

    #[test]
    fn fields_are_cut_at_the_delimiters_and_quotes_keep_them_together() {
        assert_eq!(s("a,b,c", ",", Some('"')), ["a", "b", "c"]);
        assert_eq!(s("x, y,z", ",", Some('"')), ["x", " y", "z"]);
        assert_eq!(s("\"q,r\",s,t", ",", Some('"')), ["q,r", "s", "t"]);
        assert_eq!(s("a,,b", ",", Some('"')), ["a", "", "b"]);
        assert_eq!(s("a;b,c", ";,", None), ["a", "b", "c"]);
        assert_eq!(s("\"q,r\",s", ",", None), ["\"q", "r\"", "s"]);
        assert_eq!(s("\"say \"\"hi\"\"\",x", ",", Some('"')), ["say \"hi\"", "x"]);
        assert_eq!(s("a b", "", Some('"')), ["a b"]);
    }
}
