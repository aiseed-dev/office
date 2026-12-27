//! Writing a paragraph (`w:p`): its runs, and the marks, fields, revisions, hyperlinks and
//! content controls among them.

use super::*;
use quick_xml::events::{BytesEnd, BytesStart as BS, BytesText};

type Out = Writer<Cursor<Vec<u8>>>;

/// A mark and its place: the offset in the text, the order at one offset, the mark
type Placed<'a> = (usize, u8, Mk<'a>);

/// The hyperlink around a run: its target and its other attributes
type Link = Option<(Option<String>, Option<Box<typeset::LinkAttrs>>)>;

pub(super) fn write_para(w: &mut Out, p: &Paragraph,
    imgn: &mut usize, media: &mut Vec<std::sync::Arc<Vec<u8>>>,
    cmts: &mut Vec<Comment>, bmn: &mut BmIds,
    trkn: &mut usize, author: &str, base: f32) {
    // **A paragraph that was not edited is written as it was read** ([`typeset::verbatim`])
    let kept = verbatim_pkg().and_then(|pkg| verbatim_ok(p.verbatim(pkg)));
    // The content controls of the file that hold this paragraph, around it. The ends are
    // written only for the starts that are open (a paragraph deleted or joined since the file
    // was read took its control's start or end with it), and what stays open is ended where
    // the paragraphs of the body, a cell or a part end ([`sdt_leave`])
    if !p.sdt_open.is_empty() || p.sdt_close > 0 {
        let mut q = p.clone();
        let open = std::mem::take(&mut q.sdt_open);
        let close = std::mem::take(&mut q.sdt_close) as usize;
        for r in &open {
            let _ = w.get_mut().write_all(
                format!("<w:sdt>{}{}<w:sdtContent>", r.pr, r.end_pr.as_deref().unwrap_or("")).as_bytes());
        }
        SDT_DEPTH.with(|d| d.set(d.get() + open.len()));
        match kept {
            Some(raw) => write_kept(w, raw, p, bmn),
            None => write_para(w, &q, imgn, media, cmts, bmn, trkn, author, base),
        }
        let n = close.min(SDT_DEPTH.with(|d| d.get()));
        for _ in 0..n {
            let _ = w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
        }
        SDT_DEPTH.with(|d| d.set(d.get() - n));
        return;
    }
    if let Some(raw) = kept {
        write_kept(w, raw, p, bmn);
        return;
    }
    // The pictures of an odt have no part in the package yet
    let with_pictures = odt_pictures(p, imgn, media);
    let p = with_pictures.as_ref().unwrap_or(p);
    // **セルの中の表**を持つ段落は、表そのものを書きます
    if let Some(t) = p.nested.as_deref() {
        // The marks of the paragraph go around the table
        bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place != typeset::MarkPlace::After));
        write_table(w, t, imgn, media, cmts, bmn, trkn, author, base);
        bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place == typeset::MarkPlace::After));
        return;
    }
    if p.dropcap && dropped_capital(w, p, imgn, media, cmts, bmn, trkn, author, base) {
        return;
    }
    // The marks outside the paragraph, before it
    bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place == typeset::MarkPlace::Before));
    w.write_event(Event::Start(BS::new("w:p"))).unwrap();
    para_props::write_ppr(w, p);
    if p.page_break_before && p.sect.is_some() {
        let _ = w.get_mut().write_all(br#"<w:r><w:br w:type="page"/></w:r>"#);
    }
    // A paragraph that starts in the next column: the break is the first thing in it
    if p.column_break_before {
        let _ = w.get_mut().write_all(br#"<w:r><w:br w:type="column"/></w:r>"#);
    }
    let text_len = p.text_len();
    let spans = p.field_spans();
    let spans: Vec<typeset::FieldSpan> = spans.into_iter().filter(|s| bmn.fields.contains(&s.id)).collect();
    let fields = Fields::of(p, &spans);
    // A picture put in at the caret stands where it was put, in the text
    let (new_draws, new_placed) = pictures_in_text(p, text_len, imgn, media);
    // Comments: numbered through the document, in the order of comments.xml. A comment on a
    // part of the paragraph has its range marks where the range is (17.13.4.3, 17.13.4.4)
    let cmt_ids: Vec<usize> = p.comments.iter()
        .map(|c| {
            cmts.push(c.clone());
            cmts.len()
        })
        .collect();
    let cmt_marks = comment_marks(p, text_len, &cmt_ids);
    let draw_at = drawing_places(p);
    let in_marks = marks_in_text(p, text_len, &spans, &bmn.fields, &cmt_marks, &new_draws, &draw_at);
    let cuts: Vec<usize> = in_marks.iter().map(|(o, ..)| *o).collect();
    let runs_cut = cut_runs(&p.runs, &cuts);
    // Where each cut run starts
    let run_starts: Vec<usize> = runs_cut.iter().scan(0usize, |at, r| {
        let s = *at;
        *at += r.text.len();
        Some(s)
    }).collect();
    let mut body = Body {
        w, bmn, p, base,
        fields: &fields,
        marks: &in_marks,
        runs: &runs_cut,
        run_starts: &run_starts,
        mi: 0,
        pos: 0,
        open_rev: None,
        open_link: None,
        raw_open: Vec::new(),
    };
    body.flush_to(0);
    // The comments of the paragraph that are on the whole paragraph (the others stand where
    // their range is, among the marks)
    for (id, c) in cmt_ids.iter().zip(&p.comments) {
        if !cmt_ranged(c, text_len) {
            let _ = body.w.get_mut().write_all(
                format!(r#"<w:commentRangeStart w:id="{id}"/>"#).as_bytes());
        }
    }
    // 読めなかった要素(画像など)を原文のまま返す。
    // (A drawing with a place in the text is written there: the marks below. One with no
    // place comes first)
    for (a, at) in p.anchors.iter().zip(&draw_at) {
        if at.is_some() {
            continue;
        }
        // anchors は宣言付きの <w:r>…</w:r> を丸ごと持っている
        let _ = body.w.get_mut().write_all(a.as_bytes());
    }
    // A run with run properties and no content is not written. Properties apply to what a run
    // holds (ECMA-376 17.3.2), so an empty one draws nothing and changes no line; the marks
    // (bookmarks, ranges) and fields that stood beside it are kept on their own.
    for run in &runs_cut {
        body.run(run);
    }
    body.close_all();
    // このアプリで挿した画像。部品(media・rels)は write_with が同じ番号で作る
    for (i, im) in p.images_new.iter().enumerate() {
        if new_placed[i] {
            continue;
        }
        // A picture that was named by a path and could not be loaded has no bytes: there is
        // nothing to embed (a formula with no picture yet keeps its source in the text)
        if im.bytes.is_empty() && im.tex.is_none() {
            continue;
        }
        let xml = new_picture_xml(im, imgn, media);
        let _ = body.w.get_mut().write_all(xml.as_bytes());
    }
    for (id, c) in cmt_ids.iter().zip(&p.comments) {
        if !cmt_ranged(c, text_len) {
            let _ = body.w.get_mut().write_all(format!(
                r#"<w:commentRangeEnd w:id="{id}"/><w:r><w:commentReference w:id="{id}"/></w:r>"#
            ).as_bytes());
        }
    }
    // The marks left, at the end of the text
    body.flush_to(usize::MAX);
    w.write_event(Event::End(BytesEnd::new("w:p"))).unwrap();
    bmn.write_all(w, p.bookmarks.iter().filter(|m| m.place == typeset::MarkPlace::After));
}

/// A dropped capital, as Word writes it: a paragraph in a frame with the first letter, and one with
/// the rest of the text. False when the text has no letter to drop
fn dropped_capital(w: &mut Out, p: &Paragraph,
        imgn: &mut usize, media: &mut Vec<std::sync::Arc<Vec<u8>>>,
        cmts: &mut Vec<Comment>, bmn: &mut BmIds,
        trkn: &mut usize, author: &str, base: f32) -> bool {
    // An odt says how many lines the capital covers, how many letters it takes and how
    // far it stands from the text (`w:lines` and `w:hSpace` of `w:framePr`, ECMA-376
    // 17.3.1.11); a docx's capital is one letter over two lines
    let (lines, take, space_tw) = match &p.dropcap_odf {
        Some(d) => (d.lines.max(2), d.length.max(1) as usize, (d.distance_mm * 1440.0 / 25.4).round() as i64),
        None => (2, 1, 0),
    };
    let first_text = p.runs.first().map(|r| r.text.as_str()).unwrap_or("");
    let cut: usize = first_text.chars().take(take).map(char::len_utf8).sum();
    if cut > 0 {
        let ch = &first_text[..cut];
        let r0 = p.runs.first().unwrap();
        let cap_pt = ((r0.pt(base) * 1.4 * lines as f32 * 2.0).round() as i32).to_string();
        // The character style the odt gives the capital: its face, weight and slant
        let cap_style = p.dropcap_odf.as_ref().and_then(|d| d.style.as_ref());
        let font = cap_style.and_then(|c| c.font.as_deref()).or(r0.font.as_deref());
        let mut font_xml = font.map(|f| format!(
            r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}"/>"#,
            f = esc(f))).unwrap_or_default();
        if cap_style.is_some_and(|c| c.fmt.bold) {
            font_xml.push_str("<w:b/>");
        }
        if cap_style.is_some_and(|c| c.fmt.italic) {
            font_xml.push_str("<w:i/>");
        }
        let hspace = if space_tw > 0 { format!(r#" w:hSpace="{space_tw}""#) } else { String::new() };
        let _ = w.get_mut().write_all(format!(
            concat!(
                r#"<w:p><w:pPr><w:framePr w:dropCap="drop" w:lines="{lines}"{hspace} "#,
                r#"w:wrap="around" w:vAnchor="text" w:hAnchor="text"/></w:pPr>"#,
                r#"<w:r><w:rPr>{font}<w:sz w:val="{sz}"/></w:rPr>"#,
                r#"<w:t xml:space="preserve">{t}</w:t></w:r></w:p>"#
            ),
            lines = lines, hspace = hspace, font = font_xml, sz = cap_pt, t = esc(ch)
        ).as_bytes());
        let mut rest = p.clone();
        rest.dropcap = false;
        if let Some(r) = rest.runs.first_mut() {
            r.text = r.text[cut..].to_string();
        }
        // The text lost its first characters: the marks shift with it
        for m in &mut rest.bookmarks {
            m.off = m.off.saturating_sub(cut);
        }
        write_para(w, &rest, imgn, media, cmts, bmn, trkn, author, base);
        return true;
    }
    false
}

/// The fields of a paragraph whose marks are written
struct Fields<'a> {
    spans: &'a [typeset::FieldSpan],
    /// Those written as `w:fldSimple`
    simple_ids: std::collections::HashSet<&'a str>,
    /// `EQ` fields that distribute a text: from, to, how, and the id
    eq_spans: Vec<(usize, usize, typeset::EqDistribute, &'a str)>,
}

impl<'a> Fields<'a> {
    fn of(p: &Paragraph, spans: &'a [typeset::FieldSpan]) -> Fields<'a> {
        // A simple field is written as `w:fldSimple` when the paragraph has no
        // hyperlink (the element would have to cross its boundary)
        let linked_span = |s: &typeset::FieldSpan| -> bool {
            let mut at = 0usize;
            p.runs.iter().any(|r| {
                let (a, b) = (at, at + r.text.len());
                at = b;
                a < s.to && b > s.from && has_link(&r.fmt)
            })
        };
        let simple_ids: std::collections::HashSet<&str> = spans.iter()
            .filter(|s| s.simple && !linked_span(s))
            .map(|s| s.id.as_str())
            .collect();
        // `EQ \o\ad(text, pad)` with no result: the text is in the instruction
        let eq_spans: Vec<(usize, usize, typeset::EqDistribute, &str)> = spans.iter()
            .filter(|s| !s.has_result)
            .filter_map(|s| typeset::EqDistribute::parse(&s.instr).map(|e| (s.from, s.to, e, s.id.as_str())))
            .collect();
        Fields { spans, simple_ids, eq_spans }
    }

    /// Whether a part of the text is the result of a field that was read
    fn covered(&self, a: usize, b: usize) -> bool {
        self.spans.iter().any(|s| s.has_result && s.from <= a && b <= s.to)
    }
}

/// The drawings of the new pictures that stand in the text, and which of the pictures those are
fn pictures_in_text(p: &Paragraph, text_len: usize,
        imgn: &mut usize, media: &mut Vec<std::sync::Arc<Vec<u8>>>) -> (Vec<(usize, String)>, Vec<bool>) {
    let mut new_draws: Vec<(usize, String)> = Vec::new();
    let mut new_placed = vec![false; p.images_new.len()];
    for (i, im) in p.images_new.iter().enumerate() {
        if im.off < text_len && !(im.bytes.is_empty() && im.tex.is_none()) {
            new_draws.push((im.off, new_picture_xml(im, imgn, media)));
            new_placed[i] = true;
        }
    }
    (new_draws, new_placed)
}

/// The range marks of the comments that are on a part of the paragraph
fn comment_marks(p: &Paragraph, text_len: usize, cmt_ids: &[usize]) -> Vec<(usize, u8, String)> {
    let mut cmt_marks: Vec<(usize, u8, String)> = Vec::new();
    for (id, c) in cmt_ids.iter().zip(&p.comments) {
        if let (true, Some((s, e))) = (cmt_ranged(c, text_len), c.range) {
            cmt_marks.push((s, 1, format!(r#"<w:commentRangeStart w:id="{id}"/>"#)));
            cmt_marks.push((e, 3, format!(r#"<w:commentRangeEnd w:id="{id}"/><w:r><w:commentReference w:id="{id}"/></w:r>"#)));
        }
    }
    cmt_marks
}

/// A drawing of an image in the line stands where the image stands in the text. A floating
/// one stands where the paragraph remembers it (`anchor_offs`): its position can be given
/// relative to that character (`relativeFrom="character"`, ECMA-376 20.4.3.4), and a
/// paragraph written anew must not move it. The rest are written first
fn drawing_places(p: &Paragraph) -> Vec<Option<usize>> {
    let mut draw_at = p.anchor_offsets();
    for (a, at) in p.anchors.iter().zip(&mut draw_at) {
        if at.is_none() {
            *at = p.anchor_offs.get(a).copied().filter(|off| *off > 0);
        }
    }
    draw_at
}

/// The bookmark marks inside the paragraph (ECMA-376 17.13.6), each at
/// its place in the text. The runs are cut where a mark falls inside
/// one, and the marks are written between the pieces. A mark inside a
/// run that cannot be cut (a field, a note mark, a content control,
/// ruby) is written after it.
///
/// The bookmark marks and the field marks (ECMA-376 17.16.18) go in one
/// list. At one offset a bookmark start comes first, then the field
/// marks in their own order, then the bookmark ends
fn marks_in_text<'a>(p: &'a Paragraph, text_len: usize, spans: &[typeset::FieldSpan],
        written: &std::collections::HashSet<String>, cmt_marks: &'a [(usize, u8, String)],
        new_draws: &'a [(usize, String)], draw_at: &[Option<usize>]) -> Vec<Placed<'a>> {
    let mut in_marks: Vec<Placed> = Vec::new();
    for (off, rank, x) in cmt_marks {
        in_marks.push((*off, *rank, Mk::Draw(x)));
    }
    for (off, x) in new_draws {
        in_marks.push((*off, 4, Mk::Draw(x)));
    }
    for m in p.bookmarks.iter().filter(|m| m.place == typeset::MarkPlace::In) {
        in_marks.push((m.off.min(text_len), if m.start { 1 } else { 3 }, Mk::Bm(m)));
    }
    // The end of a field that has text comes before a bookmark that starts
    // where it ends; a field with no text keeps its three marks together
    let collapsed: std::collections::HashSet<&str> = spans.iter()
        .filter(|s| s.from == s.to && p.fields.iter().filter(|m| m.id == s.id).all(|m| m.off == s.from))
        .map(|s| s.id.as_str())
        .collect();
    for m in p.fields.iter().filter(|m| written.contains(&m.id)) {
        let rank = if m.part == typeset::FieldPart::End && !collapsed.contains(m.id.as_str()) { 0 } else { 1 };
        in_marks.push((m.off.min(text_len), rank + 1, Mk::Fld(m)));
    }
    // Deleted content (a tracked change) stands where it was, after the field marks
    for d in &p.rev.deleted {
        in_marks.push((d.off.min(text_len), 2, Mk::Del(d)));
    }
    for (a, at) in p.anchors.iter().zip(draw_at) {
        if let Some(off) = at {
            in_marks.push(((*off).min(text_len), 4, Mk::Draw(a)));
        }
    }
    in_marks.sort_by_key(|(o, r, _)| (*o, *r));
    in_marks
}

/// The content of a paragraph while it is written: what is open, and how far the text has come
struct Body<'a> {
    w: &'a mut Out,
    bmn: &'a mut BmIds,
    p: &'a Paragraph,
    /// The size of the text of the document, for a run that states none
    base: f32,
    fields: &'a Fields<'a>,
    marks: &'a [Placed<'a>],
    /// The runs, cut where a mark stands, and where each starts
    runs: &'a [typeset::Run],
    run_starts: &'a [usize],
    /// The next mark to write
    mi: usize,
    /// The place in the text
    pos: usize,
    /// The insertion (`w:ins`, `w:moveTo`) that is open: runs that follow one
    /// another with the same revision go into one element. It is closed
    /// before anything that cannot stand inside it (a hyperlink, a field
    /// mark, a deletion)
    open_rev: Option<std::sync::Arc<typeset::Revision>>,
    /// The hyperlink that is open: runs that follow one another with the same
    /// target go into one `w:hyperlink`
    open_link: Link,
    /// The content controls of the file that are open (outermost first)
    raw_open: Vec<std::sync::Arc<typeset::SdtRaw>>,
}

impl Body<'_> {
    /// A mark as XML
    fn mark_xml(&mut self, m: &Mk) -> String {
        match m {
            Mk::Bm(b) => self.bmn.xml(b),
            Mk::Del(_) => String::new(),
            Mk::Draw(a) => match self.p.runs.as_slice() {
                // A paragraph with nothing but the picture: the size set for it is its run's
                [r] if r.text.is_empty() && r.fmt.footnote.is_none() => sized_drawing(a, r.size_pt.or(self.p.mark.as_ref().and_then(|m| m.size_pt))),
                _ => a.to_string(),
            },
            Mk::Fld(f) => {
                let eq = (f.part == typeset::FieldPart::Begin)
                    .then(|| self.fields.eq_spans.iter().find(|e| e.3 == f.id))
                    .flatten();
                field_mark_xml(f, self.fields.simple_ids.contains(f.id.as_str()), eq.map(|e| (&e.2, e.0, e.1)),
                    self.runs, self.run_starts)
            }
        }
    }

    /// Ends the insertion that is open
    fn close_rev(&mut self) {
        if let Some(r) = self.open_rev.take() {
            let _ = self.w.get_mut().write_all(crate::revision::close_tag(&r).as_bytes());
        }
    }

    /// Makes `want` the insertion that is open
    fn insertion(&mut self, want: Option<std::sync::Arc<typeset::Revision>>) {
        if self.open_rev != want {
            self.close_rev();
            if let Some(r) = &want {
                let _ = self.w.get_mut().write_all(
                    crate::revision::open_tag(r, crate::revision::next_id()).as_bytes());
            }
            self.open_rev = want;
        }
    }

    /// Writes the next mark
    fn flush(&mut self) {
        let m = &self.marks[self.mi].2;
        self.mi += 1;
        match m {
            // A deletion inside an insertion (`<w:ins><w:del>`, text one
            // author inserted and another deleted) goes into the open
            // element of the same insertion, or opens it
            Mk::Del(d) => {
                self.insertion(d.outer.clone());
                let _ = self.w.get_mut().write_all(del_span_xml(d).as_bytes());
            }
            _ => {
                if matches!(m, Mk::Fld(_)) {
                    self.close_rev();
                }
                let x = self.mark_xml(m);
                let _ = self.w.get_mut().write_all(x.as_bytes());
            }
        }
    }

    /// Writes the marks up to a place in the text
    fn flush_to(&mut self, pos: usize) {
        while self.mi < self.marks.len() && self.marks[self.mi].0 <= pos {
            self.flush();
        }
    }

    /// A run of the paragraph, with the marks before it and what is around it
    fn run(&mut self, run: &typeset::Run) {
        // The marks that fall before this run, and the hyperlink around it
        let rs = self.pos;
        let run_covered = self.fields.covered(rs, rs + run.text.len());
        let this_link = group_link(run, run_covered);
        // The end of a field stays inside the hyperlink it ends in
        if self.open_link != this_link {
            self.close_rev();
            while self.mi < self.marks.len() && self.marks[self.mi].0 <= self.pos
                && matches!(&self.marks[self.mi].2, Mk::Fld(f) if f.part == typeset::FieldPart::End)
            {
                self.flush();
            }
            if self.open_link.take().is_some() {
                let _ = self.w.get_mut().write_all(b"</w:hyperlink>");
            }
        }
        self.flush_to(self.pos);
        // The text of an `EQ` is written in its instruction
        if !run.text.is_empty() && self.fields.eq_spans.iter().any(|e| e.0 <= rs && rs + run.text.len() <= e.1) {
            self.pos += run.text.len();
            return;
        }
        self.controls(run);
        if self.open_link.is_none() {
            if let Some((url, attrs)) = &this_link {
                let _ = self.w.get_mut().write_all(link_open(url.as_deref(), attrs.as_deref()).as_bytes());
                self.open_link = this_link.clone();
            }
        }
        self.pos += run.text.len();
        // The insertion this run is in (`w:ins` or `w:moveTo`, 17.13.5.18,
        // 17.13.5.26), inside the hyperlink if there is one. A run with no
        // text leaves the open one as it is
        if !run.text.is_empty() || run.fmt.footnote.is_some() {
            // A cross reference or a merge field is written as `w:fldSimple`,
            // which cannot stand inside the element
            let own_field = (run.fmt.merge.is_some() || run.fmt.field.is_some()) && !run_covered;
            let want = run.fmt.rev.clone().filter(|r| r.kind.adds_text() && !own_field);
            self.insertion(want);
        }
        // 脚注・文末脚注の印。**字を持たない run** なので、下の
        // 「空の run は飛ばす」より先に書く。docx は印を run の中に置き、
        // 位置がそのまま「どの語に付いた注か」を表す
        if let Some(fr) = &run.fmt.footnote {
            self.note_mark(run, fr);
            return;
        }
        if run.text.is_empty() {
            return;
        }
        if !run_covered && self.reference(run) {
            return;
        }
        // ページ番号・ページ数の印はフィールドとして書く
        // (印の前後で run を割る)。中の「1」は開く側が計算し直す種
        let mut chunks: Vec<(Option<char>, String)> =
            vec![(None, String::new())];
        for (bi, ch) in run.text.char_indices() {
            match ch {
                // Inside a field that was read the instruction is written by
                // its marks, and the result is a number the reader of the file
                // works out again
                PAGE_MARK | PAGES_MARK if self.fields.covered(rs + bi, rs + bi + ch.len_utf8()) => {
                    chunks.last_mut().unwrap().1.push('1')
                }
                PAGE_MARK | PAGES_MARK => chunks.push((Some(ch), String::new())),
                _ => chunks.last_mut().unwrap().1.push(ch),
            }
        }
        for (mark, chunk) in chunks {
            self.piece(run, mark, &chunk);
        }
    }

    /// The content controls the file had around this run, as it wrote them
    fn controls(&mut self, run: &typeset::Run) {
        let sdt_want = sdt_chain(&run.fmt);
        if self.raw_open.iter().map(|r| r.uid).ne(sdt_want.iter().map(|r| r.uid)) {
            self.close_rev();
            if self.open_link.take().is_some() {
                let _ = self.w.get_mut().write_all(b"</w:hyperlink>");
            }
            let keep = self.raw_open.iter().zip(&sdt_want).take_while(|(a, b)| a.uid == b.uid).count();
            while self.raw_open.len() > keep {
                self.raw_open.pop();
                let _ = self.w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
            }
            for r in &sdt_want[keep..] {
                let _ = self.w.get_mut().write_all(
                    format!("<w:sdt>{}{}<w:sdtContent>", r.pr, r.end_pr.as_deref().unwrap_or("")).as_bytes());
                self.raw_open.push(r.clone());
            }
        }
    }

    /// The mark of a footnote or an endnote
    fn note_mark(&mut self, run: &typeset::Run, fr: &typeset::FootnoteRef) {
        let tag = if fr.endnote { "endnoteReference" } else { "footnoteReference" };
        let style = if fr.endnote { "EndnoteReference" } else { "FootnoteReference" };
        // The mark keeps what its run says (17.3.2.28), such as bold, and the character
        // style the file has for it, whose id need not be this one
        let mut look = run.clone();
        look.fmt.rev = None;
        look.fmt.style_id.get_or_insert_with(|| style.to_string());
        let _ = self.w.get_mut().write_all(b"<w:r>");
        write_rpr(self.w, &look);
        let _ = self.w.get_mut().write_all(format!(r#"<w:{tag} w:id="{id}"/></w:r>"#, id = esc(&fr.id)).as_bytes());
    }

    /// A cross reference or a merge field that the app holds in the format of the run. False when
    /// the run has none
    fn reference(&mut self, run: &typeset::Run) -> bool {
        // 相互参照はフィールドとして書く(見えている値をキャッシュに持つ)
        let merge_instr = run.fmt.merge.as_ref().map(|name| {
            // A name with a space is quoted, as Word writes it
            if name.contains(char::is_whitespace) {
                format!(" MERGEFIELD \"{name}\" ")
            } else {
                format!(" MERGEFIELD {name} ")
            }
        });
        let ref_instr = run.fmt.field.as_ref().map(|rf| {
            if rf.page {
                format!(" PAGEREF {} \\h ", rf.name)
            } else {
                format!(" REF {} \\h ", rf.name)
            }
        });
        let Some(instr) = ref_instr.or(merge_instr) else { return false };
        let b = if run.fmt.bold { "<w:b/>" } else { "" };
        let color = run.fmt.color.as_deref()
            .map(|c| format!(r#"<w:color w:val="{c}"/>"#))
            .unwrap_or_default();
        // 大きさは指定のある run だけ書く(無指定を焼き込まない)
        let sz_xml = run.size_pt
            .map(|pt| format!(r#"<w:sz w:val="{}"/>"#, (pt * 2.0).round() as i32))
            .unwrap_or_default();
        let _ = self.w.get_mut().write_all(format!(
            concat!(
                r#"<w:fldSimple w:instr="{instr}"><w:r><w:rPr>{b}{color}{sz}"#,
                r#"</w:rPr>"#,
                r#"<w:t xml:space="preserve">{t}</w:t></w:r></w:fldSimple>"#
            ),
            instr = esc(&instr),
            b = b,
            color = color,
            sz = sz_xml,
            t = esc(&run.text),
        ).as_bytes());
        true
    }

    /// A piece of a run: a page number or none, and the text after it
    fn piece(&mut self, run: &typeset::Run, mark: Option<char>, chunk: &str) {
        if let Some(mk) = mark {
            let instr = if mk == PAGE_MARK { " PAGE " } else { " NUMPAGES " };
            let _ = self.w.get_mut().write_all(format!(r#"<w:fldSimple w:instr="{instr}"><w:r>"#).as_bytes());
            write_rpr(self.w, run);
            let _ = self.w.get_mut().write_all(b"<w:t>1</w:t></w:r></w:fldSimple>");
        }
        if chunk.is_empty() {
            return;
        }
        // 記入欄(コンテンツコントロール)。run を w:sdt で包む
        // A control the file wrote around this run (or its paragraphs) is not written again
        let sdt_kept = sdt_is_kept(run);
        let sdt = run.fmt.sdt.as_deref().filter(|_| !sdt_kept);
        if let Some(sd) = sdt {
            let pr = sdt_pr_of_field(sd, run.text.contains('☑'));
            let _ = self.w.get_mut().write_all(
                format!("<w:sdt><w:sdtPr>{pr}</w:sdtPr><w:sdtContent>").as_bytes(),
            );
        }
        // ルビ。基底の run を w:ruby(rt + rubyBase)で包む(Word の作法)
        let ruby_rt = run.fmt.ruby.as_deref().filter(|t| !t.is_empty());
        if let Some(rt) = ruby_rt {
            self.ruby_start(run, rt);
        }
        // リンク。**読んだ的をそのまま返す** — 包まないと、開いて保存
        // しただけでリンクが黙って消える(2026-08-13 に踏んだ)
        // A run in a group is inside the `w:hyperlink` that is open already
        let linked = (self.open_link.is_none() && has_link(&run.fmt)).then_some(());
        if linked.is_some() {
            let x = link_open(run.fmt.link.as_deref(), run.fmt.link_attrs.as_deref());
            let _ = self.w.get_mut().write_all(x.as_bytes());
        }
        self.w.write_event(Event::Start(BS::new("w:r"))).unwrap();
        write_rpr(self.w, run);
        self.text(run, chunk);
        self.w.write_event(Event::End(BytesEnd::new("w:r"))).unwrap();
        if ruby_rt.is_some() {
            let _ = self.w.get_mut().write_all(b"</w:rubyBase></w:ruby></w:r>");
        }
        // The hyperlink was opened after the control (inside its content), so it closes first
        if linked.is_some() {
            self.w.write_event(Event::End(BytesEnd::new("w:hyperlink"))).unwrap();
        }
        if sdt.is_some() {
            let _ = self.w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
        }
    }

    /// The start of `w:ruby`, up to the text it stands over
    fn ruby_start(&mut self, run: &typeset::Run, rt: &str) {
        // ルビの寸法は無くても書く(hps が無いと Word がルビを出さない)。
        // 無指定の run は文書の既定で導く — run 自身の w:sz とは別の話
        let rpt = run.pt(self.base);
        let hps = rpt.round() as i32; // 半分の大きさ(半ポイント)
        let base_sz = (rpt * 2.0).round() as i32;
        let raise = (rpt * 2.0 * 0.9).round() as i32;
        // What the file wrote (the `w:rubyPr` and the `w:rt` run's properties) goes back
        // while the ruby text is the one it went with
        if let Some(k) = run.fmt.ruby_kept.as_deref().filter(|k| k.text == rt) {
            let _ = self.w.get_mut().write_all(format!(
                r#"<w:r><w:ruby>{}<w:rt><w:r>{}<w:t xml:space="preserve">{}</w:t></w:r></w:rt><w:rubyBase>"#,
                k.pr, k.rt_rpr, esc(rt)
            ).as_bytes());
        } else {
        let _ = self.w.get_mut().write_all(format!(
            concat!(
                // w:ruby は run の中(ECMA-376 §17.3.3.25 — 親は w:r)。
                // 段落直下に置くと LibreOffice が基底ごと落とす(実測)
                r#"<w:r><w:ruby><w:rubyPr><w:rubyAlign w:val="center"/>"#,
                r#"<w:hps w:val="{hps}"/><w:hpsRaise w:val="{raise}"/>"#,
                r#"<w:hpsBaseText w:val="{base}"/><w:lid w:val="ja-JP"/>"#,
                r#"</w:rubyPr><w:rt><w:r><w:rPr>"#,
                r#"<w:rFonts w:hint="eastAsia"/><w:sz w:val="{hps}"/>"#,
                r#"</w:rPr><w:t xml:space="preserve">{rt}</w:t></w:r></w:rt>"#,
                r#"<w:rubyBase>"#
            ),
            hps = hps, raise = raise, base = base_sz, rt = esc(rt)
        ).as_bytes());
        }
    }

    /// The characters of a piece: text, line breaks, tabs, symbols and non-breaking hyphens
    fn text(&mut self, run: &typeset::Run, chunk: &str) {
        for (i, seg) in chunk.split('\n').enumerate() {
            if i > 0 { self.w.write_event(Event::Empty(BS::new("w:br"))).unwrap(); }
            // タブは要素(w:tab)。w:t の中に生のタブを書くと Word が潰す
            for (j, part) in seg.split('\t').enumerate() {
                if j > 0 { self.w.write_event(Event::Empty(BS::new("w:tab"))).unwrap(); }
                // The characters of a `w:sym` run are written as symbols again
                if let Some(face) = &run.fmt.sym_font {
                    for c in part.chars() {
                        let mut e = BS::new("w:sym");
                        e.push_attribute(("w:font", face.as_str()));
                        e.push_attribute(("w:char", format!("{:04X}", c as u32).as_str()));
                        self.w.write_event(Event::Empty(e)).unwrap();
                    }
                    continue;
                }
                // U+2011 is the non-breaking hyphen: an element, as Word writes it
                for (k, piece) in part.split('\u{2011}').enumerate() {
                    if k > 0 { self.w.write_event(Event::Empty(BS::new("w:noBreakHyphen"))).unwrap(); }
                    if piece.is_empty() { continue }
                    let mut t = BS::new("w:t");
                    t.push_attribute(("xml:space", "preserve"));
                    self.w.write_event(Event::Start(t)).unwrap();
                    self.w.write_event(Event::Text(BytesText::new(piece))).unwrap();
                    self.w.write_event(Event::End(BytesEnd::new("w:t"))).unwrap();
                }
            }
        }
    }

    /// Ends what is open after the last run
    fn close_all(&mut self) {
        // The end of a field that ends with the last run stays in the hyperlink
        while self.mi < self.marks.len() && matches!(&self.marks[self.mi].2, Mk::Fld(f) if f.part == typeset::FieldPart::End) {
            self.flush();
        }
        self.close_rev();
        if self.open_link.take().is_some() {
            let _ = self.w.get_mut().write_all(b"</w:hyperlink>");
        }
        for _ in self.raw_open.drain(..) {
            let _ = self.w.get_mut().write_all(b"</w:sdtContent></w:sdt>");
        }
    }
}
