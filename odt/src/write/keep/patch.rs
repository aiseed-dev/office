//! The parts of the package with the edited blocks in them

use super::*;

pub(super) struct Patch {
    pub(super) content: String,
    /// `None`: `styles.xml` stays as it is
    pub(super) styles: Option<String>,
    pub(super) pictures: Vec<(String, Arc<Vec<u8>>, &'static str)>,
    pub(super) notes: Vec<String>,
}

/// The file the document was read from
pub(super) struct Original<'a> {
    pub(super) doc: &'a Document,
    pub(super) trace: &'a Trace,
    pub(super) content: &'a str,
    pub(super) styles: &'a str,
    /// The file records changes
    pub(super) recorded: bool,
}

/// The master page a section begins with, as the file names it, and its page number
type Master = Option<(String, Option<i32>)>;

pub(super) fn patch(
    doc: &Document,
    was: &Original,
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    opts: &Options,
) -> Option<Patch> {
    // (The places of the elements are counted in bytes, which a byte order mark would shift)
    if was.content.starts_with('\u{feff}') {
        return give_up("a byte order mark");
    }
    let body = scan(was.content)?;
    // (Fields that declare a new variable need a declaration, which the file has not)
    let (vars, users) = super::super::variables_of(doc);
    let (old_vars, old_users) = super::super::variables_of(was.doc);
    if vars.keys().any(|k| !old_vars.contains_key(k)) || users.keys().any(|k| !old_users.contains_key(k)) {
        return give_up("a new variable");
    }

    let mut plan =
        Plan { trace: was.trace, map: matching(was.doc, doc), stay: HashSet::new(), ops: Vec::new(), cursor: 0, gone: Vec::new() };
    let old_sections = super::super::page::sections(was.doc);
    let sections = super::super::page::sections(doc);
    let marks = &was.trace.marks;
    let masters: Vec<Master> =
        old_sections.iter().map(|s| marks.iter().find(|m| m.0 == s.start).map(|m| (m.1.clone(), m.2))).collect();
    if sections.len() != masters.len() {
        return give_up("the sections changed");
    }
    let starts: Vec<(usize, usize)> = old_sections
        .iter()
        .zip(&sections)
        .zip(&masters)
        .filter(|(_, m)| m.is_some())
        .map(|((a, b), _)| (a.start, b.start))
        .collect();
    plan.choose(&body, doc, &starts);
    plan.walk(&body, &mut Vec::new(), doc.blocks.len());
    plan.gen(doc.blocks.len());

    let mut w = W::new(doc);
    w.init_styles();
    w.tracked.record = opts.record_changes;
    let trees = [xml::parse(was.content), xml::parse(was.styles)];
    take_names(&mut w, &trees);
    let pictures_of_file = take_pictures(&mut w, zip)?;
    w.lists.file = lists_of_file(&mut w, was, &body, &plan.gone)?;

    let mut new_body = String::new();
    let mut written: Vec<Block> = Vec::new();
    for op in &plan.ops {
        match op {
            Op::Copy(r) => new_body.push_str(&was.content[r.clone()]),
            Op::Gen(from, to) => {
                written.extend_from_slice(&doc.blocks[*from..*to]);
                new_body.push_str(&write_blocks(&mut w, doc, *from..*to, &sections, &masters)?);
            }
        }
    }
    put_changes(&mut w, was, &body, &mut new_body, opts.record_changes)?;
    w.finish_lists();
    // The declarations of the user fields state their values: a filled field changes its own
    for (name, (kind, value)) in users.iter().filter(|(k, v)| old_users.get(*k).is_some_and(|o| o != *v)) {
        if !set_declared(&mut new_body, name, super::super::value_attr(kind), value) {
            return give_up("a user field without a declaration");
        }
    }

    let auto: String = w.content.xml.concat();
    let add_styles = styles_lacking(&mut w, &trees, &format!("{new_body}{auto}"));
    let mut content = String::with_capacity(was.content.len() + new_body.len());
    content.push_str(&was.content[..body.open_end]);
    content.push_str(&new_body);
    content.push_str(&was.content[body.close_start..]);
    let faces = faces_lacking(&w, &trees[0], &format!("{new_body}{auto}"));
    insert_into(&mut content, "office:font-face-decls", &faces, &["<office:automatic-styles", "<office:body"])?;
    insert_into(&mut content, "office:automatic-styles", &auto, &["<office:body"])?;
    namespaces(&mut content, "<office:document-content", &format!("{faces}{auto}{new_body}"))?;
    let styles = if add_styles.is_empty() {
        None
    } else {
        let mut s = was.styles.to_string();
        let faces = faces_lacking(&w, &trees[1], &add_styles);
        insert_into(&mut s, "office:font-face-decls", &faces, &["<office:styles"])?;
        insert_into(&mut s, "office:styles", &add_styles, &["<office:automatic-styles", "<office:master-styles"])?;
        namespaces(&mut s, "<office:document-styles", &format!("{faces}{add_styles}"))?;
        Some(s)
    };
    let notes = notes_of(&w, doc, written);
    let pictures = w.pictures.split_off(pictures_of_file);
    Some(Patch { content, styles, pictures, notes })
}

fn walk_nodes<'a>(n: &'a Node, f: &mut dyn FnMut(&'a Node)) {
    for c in n.nodes() {
        f(c);
        walk_nodes(c, f);
    }
}

/// The number at the end of a name
fn trailing_number(s: &str) -> u32 {
    let digits = s.len() - s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    s[s.len() - digits..].parse().unwrap_or(0)
}

/// The names the file uses are not given to anything new
fn take_names(w: &mut W, trees: &[Node]) {
    let (mut frames, mut comments, mut changes) = (0u32, 0u32, 0u32);
    for t in trees {
        walk_nodes(t, &mut |n| {
            for (k, v) in &n.attrs {
                match k.as_str() {
                    "draw:name" => frames = frames.max(trailing_number(v)),
                    "office:name" => comments = comments.max(trailing_number(v)),
                    "text:id" if v.starts_with("ct") => changes = changes.max(trailing_number(v)),
                    "style:name" | "xml:id" | "text:id" | "table:name" => {}
                    _ => continue,
                }
                w.taken.insert(v.clone());
            }
        });
    }
    w.next_frame = frames;
    w.next_comment = comments;
    w.tracked.next = changes;
}

/// Pictures the file has are used again. Gives their number
fn take_pictures(w: &mut W, zip: &mut zip::ZipArchive<Cursor<&[u8]>>) -> Option<usize> {
    let mut names: Vec<String> = zip.file_names().filter(|n| n.starts_with("Pictures/")).map(str::to_string).collect();
    names.sort();
    for n in names {
        let mut v = Vec::new();
        zip.by_name(&n).ok()?.read_to_end(&mut v).ok()?;
        w.pictures.push((n, Arc::new(v), ""));
    }
    Some(w.pictures.len())
}

/// The elements below `el` with their places, each after those it holds
fn elements<'a>(el: &'a El, path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, &'a El)>) {
    for (i, k) in el.kids.iter().enumerate() {
        path.push(i);
        if container(&k.name) && !k.kids.is_empty() {
            elements(k, path, out);
        }
        out.push((path.clone(), k));
        path.pop();
    }
}

/// The lists below `n` that are not in another list
fn outer_lists<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
    for c in n.nodes() {
        if c.name == "text:list" {
            out.push(c);
        } else {
            outer_lists(c, out);
        }
    }
}

/// How the file wrote the lists of the document, by their ids. The names of the tables and the
/// ids of the notes in the elements that are written again (`gone`) go to the writer
fn lists_of_file(
    w: &mut W,
    was: &Original,
    body: &El,
    gone: &[(Vec<usize>, Range<usize>)],
) -> Option<HashMap<u32, FileList>> {
    let mut lists: HashMap<u32, FileList> = HashMap::new();
    // The lists that an element written again had
    let mut again: HashSet<u32> = HashSet::new();
    let gone: HashSet<&[usize]> = gone.iter().map(|(p, _)| p.as_slice()).collect();
    let mut all: Vec<(Vec<usize>, &El)> = Vec::new();
    elements(body, &mut Vec::new(), &mut all);
    for (path, el) in all {
        if container(&el.name) && !el.kids.is_empty() {
            continue;
        }
        let is_gone = (1..=path.len()).any(|k| gone.contains(&path[..k]));
        if !is_gone && el.name != "text:list" {
            continue;
        }
        let bytes = &was.content[el.start..el.end];
        // (A change that starts or ends in an element that goes leaves its record without an end)
        if is_gone && bytes.contains("<text:change") {
            return give_up("tracked changes in the edited part");
        }
        let (a, b) = was.trace.spans.get(&path).copied().unwrap_or((0, 0));
        let mut ids: Vec<u32> = Vec::new();
        typeset::each_paragraph(&was.doc.blocks[a..b], &mut |p| {
            ids.extend(p.list_id.filter(|i| ids.last() != Some(i)));
        });
        let tree = xml::parse(bytes);
        let mut found: Vec<&Node> = Vec::new();
        outer_lists(&tree, &mut found);
        for (list, id) in found.iter().zip(&ids) {
            let entry = lists.entry(*id).or_insert_with(|| FileList {
                style: list.attr("text:style-name").unwrap_or_default().to_string(),
                ..Default::default()
            });
            let xml_id = list.attr("xml:id").map(str::to_string);
            if is_gone {
                again.insert(*id);
                let mut attrs = String::new();
                for (k, v) in &list.attrs {
                    let _ = write!(attrs, r#" {k}="{}""#, esc(v));
                }
                entry.opens.push_back((attrs, xml_id));
            } else if xml_id.is_some() && !again.contains(id) {
                // The last one before those written again: they go on from it
                entry.last_id = xml_id;
            }
        }
        if is_gone {
            walk_nodes(&tree, &mut |n| match n.name.as_str() {
                "table:table" => w.table_names.extend(n.attr("table:name").map(str::to_string)),
                "text:note" => {
                    let k = usize::from(n.attr("text:note-class") == Some("endnote"));
                    w.note_ids[k].extend(n.attr("text:id").map(str::to_string));
                }
                _ => {}
            });
        }
    }
    Some(lists)
}

/// The XML of the blocks `range`, section by section
fn write_blocks(
    w: &mut W,
    doc: &Document,
    range: Range<usize>,
    sections: &[super::super::page::Sec],
    masters: &[Master],
) -> Option<String> {
    // The notes before these blocks
    let mut count = [0usize; 2];
    typeset::each_paragraph(&doc.blocks[..range.start], &mut |p| {
        for f in p.runs.iter().filter_map(|r| r.fmt.footnote.as_ref()) {
            count[usize::from(f.endnote)] += 1;
        }
    });
    w.note_count = count;
    let mut out = String::new();
    for (sec, master) in sections.iter().zip(masters) {
        let (a, b) = (sec.start.max(range.start), sec.end.min(range.end));
        if a >= b {
            continue;
        }
        if a == sec.start {
            w.pending_master = master.clone();
        }
        let b = if b == sec.end && super::super::page::is_section_stub(doc, b - 1) { b - 1 } else { b };
        out.push_str(&w.items(items_of_blocks(&doc.blocks[a..b]), "Standard"));
        w.pending_master = None;
    }
    if !w.tracked.is_closed() {
        return give_up("a tracked change goes on past the edited part");
    }
    Some(out)
}

/// The list of the tracked changes: the records of the file stay, the new ones are added
fn put_changes(w: &mut W, was: &Original, body: &El, new_body: &mut String, record: bool) -> Option<()> {
    w.tracked.record = false;
    let regions = w.tracked_changes_xml();
    let regions = regions.find('>').map_or("", |i| &regions[i + 1..]).trim_end_matches("</text:tracked-changes>");
    if regions.is_empty() && record == was.recorded {
        return Some(());
    }
    let open = format!(r#"<text:tracked-changes text:track-changes="{record}">"#);
    match body.kids.iter().find(|k| k.name == "text:tracked-changes") {
        Some(el) => {
            // (The element of the file stood among the bytes copied: it is found again)
            let old = &was.content[el.start..el.end];
            let inner = if el.open_end < el.end { &was.content[el.open_end..el.close_start] } else { "" };
            let at = new_body.find(old)?;
            new_body.replace_range(at..at + old.len(), &format!("{open}{inner}{regions}</text:tracked-changes>"));
        }
        None => new_body.insert_str(0, &format!("{open}{regions}</text:tracked-changes>")),
    }
    Some(())
}

/// The definitions for `styles.xml` that `text` names, or that one of them names, and the file
/// lacks
fn styles_lacking(w: &mut W, trees: &[Node], text: &str) -> String {
    let mut candidates = w.style_defs();
    for (_, x) in &w.gradients {
        candidates.push_str(x);
    }
    let key = |n: &Node| -> Option<(String, String)> {
        let name = n.attr("style:name").or_else(|| n.attr("draw:name"))?;
        let family = if n.name == "style:style" { n.attr("style:family").unwrap_or_default() } else { n.name.as_str() };
        Some((family.to_string(), name.to_string()))
    };
    let mut have: HashSet<(String, String)> = HashSet::new();
    for t in trees {
        walk_nodes(t, &mut |n| have.extend(key(n)));
    }
    let mut lacking: Vec<(String, String)> = Vec::new();
    for n in xml::parse(&candidates).nodes() {
        if let Some(k) = key(n).filter(|k| !have.contains(k)) {
            have.insert(k.clone());
            lacking.push((k.1, n.to_xml()));
        }
    }
    let mut add = String::new();
    let mut named = text.to_string();
    loop {
        let (used, left): (Vec<_>, Vec<_>) =
            lacking.into_iter().partition(|(name, _)| named.contains(&format!("=\"{}\"", esc(name))));
        lacking = left;
        if used.is_empty() {
            return add;
        }
        for (_, x) in used {
            named.push_str(&x);
            add.push_str(&x);
        }
    }
}

/// The declarations of the fonts that `used` names and the part `tree` lacks
fn faces_lacking(w: &W, tree: &Node, used: &str) -> String {
    let mut have: HashSet<String> = HashSet::new();
    walk_nodes(tree, &mut |n| {
        if n.name == "style:font-face" {
            have.extend(n.attr("style:name").map(str::to_string));
        }
    });
    let is_used = |name: &str| {
        let value = format!("=\"{}\"", esc(name));
        used.match_indices(&value)
            .any(|(i, _)| used[..i].rsplit(' ').next().is_some_and(|k| k.starts_with("style:font-name")))
    };
    let mut out = String::new();
    walk_nodes(&xml::parse(&w.font_decls()), &mut |n| {
        let name = n.attr("style:name").filter(|_| n.name == "style:font-face");
        if name.is_some_and(|name| !have.contains(name) && is_used(name)) {
            out.push_str(&n.to_xml());
        }
    });
    out
}

/// The notes of what could not be written. They are about the blocks written again
fn notes_of(w: &W, doc: &Document, written: Vec<Block>) -> Vec<String> {
    let mut part = Document { blocks: written, odf_source: true, ..Default::default() };
    part.footnotes = doc.footnotes.clone();
    let mut said = W::new(&part);
    said.unwritten_notes();
    let mut notes = said.notes;
    for n in &w.notes {
        if !notes.contains(n) {
            notes.push(n.clone());
        }
    }
    notes
}
