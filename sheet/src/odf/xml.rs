//! A small tree of an XML part. The parts of an odt are small, and the
//! style chain and the body both want to look around in them, so the tree is
//! read whole. Names keep the prefix as written (`text:p`): LibreOffice and
//! Word write the standard ones.

use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Kid>,
}

#[derive(Debug, Clone)]
pub enum Kid {
    Node(Node),
    Text(String),
}

/// How many levels of elements a part may nest. LibreOffice and Word write a
/// few dozen at most. The tree is walked by recursive code (conversion, `to_xml`,
/// the drop of the tree), so without a limit a hostile file overflows the stack
/// of the whole app.
pub const MAX_DEPTH: usize = 256;

/// The attribute that the root of a cut tree carries (see `Node::is_cut`)
const CUT_MARK: &str = "#nested-too-deep";

/// The error text of a part nested deeper than `MAX_DEPTH`
pub fn too_deep() -> String {
    format!("XML の入れ子が深すぎます(上限は {MAX_DEPTH} 段です)。開きません")
}

/// Checks the nesting of a part without building the tree: `Err` when the
/// elements nest deeper than `MAX_DEPTH`. A reader that returns `Result` calls
/// this before `parse`; `parse` itself cuts the tree, so it is safe either way.
pub fn check_depth(xml: &str) -> Result<(), String> {
    let mut r = Reader::from_str(xml);
    let mut depth = 0usize;
    loop {
        match r.read_event() {
            Ok(Event::Start(_)) => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(too_deep());
                }
            }
            Ok(Event::Empty(_)) if depth >= MAX_DEPTH => return Err(too_deep()),
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) | Err(_) => return Ok(()),
            _ => {}
        }
    }
}

impl Node {
    /// True for the root of a tree that `parse` cut because elements nested
    /// deeper than `MAX_DEPTH`: the deeper elements are not in the tree
    #[cfg(test)]
    pub fn is_cut(&self) -> bool {
        self.attr(CUT_MARK).is_some()
    }

    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    /// The child elements
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.kids.iter().filter_map(|k| match k {
            Kid::Node(n) => Some(n),
            Kid::Text(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.nodes().find(|n| n.name == name)
    }

    /// The element written out as XML text (names as they were read)
    pub fn to_xml(&self) -> String {
        let mut s = String::new();
        self.write_xml(&mut s);
        s
    }

    fn write_xml(&self, s: &mut String) {
        s.push('<');
        s.push_str(&self.name);
        for (k, v) in &self.attrs {
            s.push(' ');
            s.push_str(k);
            s.push_str("=\"");
            escape(v, s, true);
            s.push('"');
        }
        if self.kids.is_empty() {
            s.push_str("/>");
            return;
        }
        s.push('>');
        for k in &self.kids {
            match k {
                Kid::Node(n) => n.write_xml(s),
                Kid::Text(t) => escape(t, s, false),
            }
        }
        s.push_str("</");
        s.push_str(&self.name);
        s.push('>');
    }
}

fn escape(t: &str, s: &mut String, attr: bool) {
    for c in t.chars() {
        match c {
            '&' => s.push_str("&amp;"),
            '<' => s.push_str("&lt;"),
            '>' => s.push_str("&gt;"),
            '"' if attr => s.push_str("&quot;"),
            _ => s.push(c),
        }
    }
}

/// Parse a part; a part that does not parse gives what was read up to the
/// error, since a damaged odt is better shown in part than not at all.
/// Elements nested deeper than `MAX_DEPTH` are left out, and the root says so
/// (`Node::is_cut`).
pub fn parse(xml: &str) -> Node {
    let mut r = Reader::from_str(xml);
    let mut stack: Vec<Node> = vec![Node { name: "#root".into(), ..Default::default() }];
    // How many open elements lie below the limit. They are left out, with all
    // that they hold
    let mut left_out = 0usize;
    let mut cut = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(_)) if left_out > 0 || stack.len() > MAX_DEPTH => {
                left_out += 1;
                cut = true;
            }
            Ok(Event::Empty(_)) if left_out > 0 || stack.len() > MAX_DEPTH => cut = true,
            Ok(Event::Start(e)) => stack.push(open(&e)),
            Ok(Event::Empty(e)) => {
                let n = open(&e);
                if let Some(top) = stack.last_mut() {
                    top.kids.push(Kid::Node(n));
                }
            }
            Ok(Event::End(_)) if left_out > 0 => left_out -= 1,
            Ok(Event::End(_)) => {
                if stack.len() > 1 {
                    let n = stack.pop().expect("stack");
                    if let Some(top) = stack.last_mut() {
                        top.kids.push(Kid::Node(n));
                    }
                }
            }
            Ok(Event::Text(_)) | Ok(Event::CData(_)) if left_out > 0 => {}
            Ok(Event::Text(t)) => {
                if let (Ok(s), Some(top)) = (t.unescape(), stack.last_mut()) {
                    top.kids.push(Kid::Text(s.into_owned()));
                }
            }
            Ok(Event::CData(t)) => {
                if let Some(top) = stack.last_mut() {
                    top.kids.push(Kid::Text(String::from_utf8_lossy(&t).into_owned()));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    while stack.len() > 1 {
        let n = stack.pop().expect("stack");
        if let Some(top) = stack.last_mut() {
            top.kids.push(Kid::Node(n));
        }
    }
    let mut root = stack.pop().unwrap_or_default();
    if cut {
        root.attrs.push((CUT_MARK.into(), MAX_DEPTH.to_string()));
    }
    root
}

fn open(e: &quick_xml::events::BytesStart<'_>) -> Node {
    let attrs = e
        .attributes()
        .flatten()
        .filter_map(|a| {
            let v = a.unescape_value().ok()?.into_owned();
            Some((String::from_utf8_lossy(a.key.as_ref()).into_owned(), v))
        })
        .collect();
    Node { name: String::from_utf8_lossy(e.name().as_ref()).into_owned(), attrs, kids: Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_read_into_a_tree() {
        let t = parse(r#"<a x="1"><b>hi &amp; bye</b><c/></a>"#);
        let a = t.child("a").expect("a");
        assert_eq!(a.attr("x"), Some("1"));
        let b = a.child("b").expect("b");
        assert!(matches!(&b.kids[0], Kid::Text(s) if s == "hi & bye"));
        assert!(a.child("c").is_some());
    }

    #[test]
    fn a_node_is_written_out_again() {
        let t = parse(r#"<a x="1&quot;&amp;"><b>hi &amp; bye &lt;</b><c/></a>"#);
        let a = t.child("a").expect("a");
        assert_eq!(a.to_xml(), r#"<a x="1&quot;&amp;"><b>hi &amp; bye &lt;</b><c/></a>"#);
    }

    const N: usize = 100_000;

    fn on_8mb<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new().stack_size(8 << 20).spawn(f).unwrap().join().unwrap()
    }

    fn nested(open: &str, close: &str, n: usize) -> String {
        format!("{}x{}", open.repeat(n), close.repeat(n))
    }

    fn tree_depth(n: &Node) -> usize {
        // Iterative on purpose: the tree is cut, so it is shallow, but a test must not depend on it
        let mut deepest = 0;
        let mut stack = vec![(n, 0usize)];
        while let Some((n, d)) = stack.pop() {
            deepest = deepest.max(d);
            stack.extend(n.nodes().map(|k| (k, d + 1)));
        }
        deepest
    }

    #[test]
    fn closed_elements_nested_too_deep_are_cut() {
        on_8mb(|| {
            let xml = nested("<a>", "</a>", N);
            let t = parse(&xml);
            assert!(t.is_cut());
            assert!(tree_depth(&t) <= MAX_DEPTH);
            assert!(check_depth(&xml).is_err());
            // what walks the tree after the parse is bounded too
            let _ = t.clone().to_xml();
            drop(t);
        });
    }

    #[test]
    fn unclosed_elements_nested_too_deep_are_cut() {
        on_8mb(|| {
            let xml = "<a>".repeat(N);
            let t = parse(&xml);
            assert!(t.is_cut());
            assert!(tree_depth(&t) <= MAX_DEPTH);
            assert!(check_depth(&xml).is_err());
            let _ = t.to_xml();
        });
    }

    #[test]
    fn empty_elements_below_the_deepest_are_cut() {
        on_8mb(|| {
            let xml = format!("{}<b/>{}", "<a>".repeat(N), "</a>".repeat(N));
            let t = parse(&xml);
            assert!(t.is_cut());
            assert!(tree_depth(&t) <= MAX_DEPTH);
        });
    }

    #[test]
    fn nesting_at_the_limit_is_kept() {
        let xml = nested("<a>", "</a>", MAX_DEPTH);
        let t = parse(&xml);
        assert!(!t.is_cut());
        assert_eq!(tree_depth(&t), MAX_DEPTH);
        assert!(check_depth(&xml).is_ok());
        assert!(check_depth(&nested("<a>", "</a>", MAX_DEPTH + 1)).is_err());
    }

    #[test]
    fn check_depth_ignores_text_and_empty_elements() {
        assert!(check_depth("<a><b/><c>t</c></a>").is_ok());
        assert!(check_depth(&format!("{}<b/>{}", "<a>".repeat(MAX_DEPTH), "</a>".repeat(MAX_DEPTH))).is_err());
        assert!(check_depth(&"<a/>".repeat(N)).is_ok());
    }

    #[test]
    fn a_broken_part_gives_what_was_read() {
        let t = parse("<a><b>x</b><c>");
        assert!(t.child("a").and_then(|a| a.child("b")).is_some());
    }
}
