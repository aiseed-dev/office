//! Print the layout-relevant properties of every paragraph and run of an odt after the
//! layout's composition (`paper::compose_doc`), one line each, to compare two readers or two
//! versions of the composition:
//!
//! ```text
//! cargo run -q -p paper --example odt_composed -- in.odt... > composed.txt
//! ```
//!
//! What a style gives a paragraph is part of the line, so a change in where the reader keeps a
//! property (in the paragraph or in the style) shows up here only when the printed result
//! changes.

use typeset::{Block, Document, Paragraph};

fn para(out: &mut String, tag: &str, p: &Paragraph) {
    use std::fmt::Write;
    let _ = writeln!(
        out,
        "{tag} P role={:?} align={:?} ind={} left={} right={} first={} before={:.2} after={:.2} line={:.3} linept={:?} tabs={:?} keepn={:?} keepl={:?} widow={:?} ctx={:?} flags={:?} border={:?} shade={:?} sde={:?} sdn={:?} list={:?} ltext={:?} lid={:?} brk={} nogrid={:?} auto={:?}/{:?} lcolor={:?} lsize={:?} lfont={:?} lbold={} itta={}{}{}{}{} sid={:?}",
        p.style, p.align, p.indent, p.left_twips, p.right_twips, p.first_line_twips, p.space_before_pt, p.space_after_pt,
        p.line_spacing, p.line_pt, p.tab_stops, p.keep_next, p.keep_lines, p.widow_control, p.contextual_spacing, p.flags,
        p.border, p.shade, p.auto_space_de, p.auto_space_dn, p.list, p.list_text, p.list_id.is_some(), p.page_break_before,
        p.no_grid, p.auto_before, p.auto_after, p.list_color, p.list_size_pt, p.list_font, p.list_bold, p.align_explicit as u8, p.before_explicit as u8, p.after_explicit as u8, p.line_explicit as u8, p.indent_explicit as u8, p.style_id
    );
    for r in &p.runs {
        let mut f = r.fmt.clone();
        f.style_id = None;
        f.explicit = Default::default();
        let _ = writeln!(out, "{tag}   R {:?} size={:?} font={:?} {:?}", r.text, r.size_pt, r.font, f);
    }
    if let Some(m) = &p.mark {
        let mut f = m.fmt.clone();
        f.style_id = None;
        f.explicit = Default::default();
        let _ = writeln!(out, "{tag}   M size={:?} font={:?} {:?}", m.size_pt, m.font, f);
    }
}

fn dump(d: &Document, out: &mut String) {
    for b in &d.blocks {
        match b {
            Block::Para(p) => para(out, "B", p),
            Block::Table(t) => {
                for p in t.all_paragraphs() {
                    para(out, "T", p);
                }
            }
        }
    }
    for p in &d.header.paragraphs {
        para(out, "H", p);
    }
    for p in &d.footer.paragraphs {
        para(out, "F", p);
    }
    for (k, s) in &d.sect_hf {
        for p in s.header.paragraphs.iter().chain(&s.footer.paragraphs) {
            para(out, &format!("S{k}"), p);
        }
    }
    for n in &d.footnotes {
        for p in &n.paragraphs {
            para(out, "N", p);
        }
    }
}

fn main() {
    if let Ok(path) = std::env::var("ODT_STYLES") {
        let f = std::fs::File::open(&path).unwrap();
        let (doc, _) = odt::read(std::io::BufReader::new(f)).unwrap();
        for s in &doc.styles {
            println!("{} {:?} {:?}", s.id, s.para, s.look);
        }
        println!("default {:?}", doc.odf_default);
        return;
    }
    for path in std::env::args().skip(1) {
        let name = std::path::Path::new(&path).file_name().unwrap().to_string_lossy().to_string();
        println!("=== {name}");
        let f = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) => {
                println!("open failed: {e}");
                continue;
            }
        };
        match odt::read(std::io::BufReader::new(f)) {
            Ok((doc, _)) => {
                let composed = paper::compose_doc(&doc, None);
                if std::env::var_os("ODT_FULL").is_some() {
                    let mut c = composed.clone();
                    c.styles.clear();
                    println!("{:#?}", c);
                    continue;
                }
                let mut out = String::new();
                dump(&composed, &mut out);
                print!("{out}");
            }
            Err(e) => println!("read failed: {e}"),
        }
    }
}
