//! Cuts the strip of text into columns and pages, section by section.
use super::*;

/// The geometry of the sections. A document whose sections are not listed is one section
pub(super) struct Sections {
    pages: Vec<PageSetup>,
    /// The height of the strip where each section starts
    pub(super) starts: Vec<f32>,
    new_page: Vec<bool>,
    /// The pages of the section are cut here: it has columns, or a section with columns
    /// follows it on its last page. The pagination cuts the pages of the others
    cuts: Vec<bool>,
    /// Where the body starts on the pages of each section
    tops: Vec<f32>,
    /// How high the body of each section is
    heights: Vec<f32>,
}

impl Sections {
    /// `first` is the page of the first section with the pushes of the header and the footer,
    /// and `y0_mm` where its body starts
    pub(super) fn new(sheet: &Sheet, first: &PageSetup, y0_mm: f32) -> Sections {
        let listed = if sheet.num_sects.len() >= 2 { &sheet.num_sects[..] } else { &[] };
        let one = listed.is_empty();
        let stated = listed.first().map_or(*first, |s| s.page);
        let push_bottom = first.bottom_mm - stated.bottom_mm;
        let mut pages: Vec<PageSetup> = if one { vec![*first] } else { listed.iter().map(|s| s.page).collect() };
        let tops: Vec<f32> = (0..pages.len()).map(|s| if s == 0 { y0_mm } else { y0_mm + (pages[s].top_mm - stated.top_mm) }).collect();
        pages[0] = *first;
        let heights = (0..pages.len())
            .map(|s| (pages[s].h_mm - (pages[s].bottom_mm + if s == 0 { 0.0 } else { push_bottom }) - tops[s]).max(10.0))
            .collect();
        let new_page: Vec<bool> = if one { vec![true] } else { listed.iter().map(|s| s.new_page).collect() };
        let in_columns = |s: usize| pages[s].cols() > 1;
        let cuts = (0..pages.len())
            .map(|s| in_columns(s) || (s + 1..pages.len()).take_while(|&t| !new_page[t]).any(in_columns))
            .collect();
        let starts = if one { vec![0.0] } else { listed.iter().map(|s| s.at).collect() };
        Sections { pages, starts, new_page, cuts, tops, heights }
    }

    pub(super) fn len(&self) -> usize {
        self.pages.len()
    }

    pub(super) fn page(&self, s: usize) -> &PageSetup {
        &self.pages[s]
    }

    pub(super) fn height(&self, s: usize) -> f32 {
        self.heights[s]
    }

    /// The section at a height of the strip
    pub(super) fn at(&self, y: f32) -> usize {
        self.starts.iter().rposition(|start| *start <= y + 0.01).unwrap_or(0)
    }

    /// Where the next section starts, when it goes on in the last page of this one
    fn next_goes_on(&self, s: usize) -> Option<f32> {
        (s + 1 < self.len() && !self.new_page[s + 1]).then(|| self.starts[s + 1])
    }
}

/// One column of a page, from the strip's height `y0` on
pub(super) struct Strip {
    pub(super) page: usize,
    pub(super) col: usize,
    /// The height where it begins (as [`Atom::head`])
    pub(super) y0: f32,
    /// The height in the page where it begins
    pub(super) top: f32,
    pub(super) sec: usize,
    /// Its first atom
    pub(super) first: usize,
}

/// A page the fold made
#[derive(Clone)]
pub(super) struct MadePage {
    /// The height of its paper
    pub(super) height: f32,
    /// Where the body starts
    pub(super) top: f32,
    /// How far down its text was cut into columns
    pub(super) cut: f32,
}

/// The strip cut into columns
pub(super) struct Folded {
    pub(super) strips: Vec<Strip>,
    /// The column of each atom
    pub(super) atom_strip: Vec<usize>,
    pub(super) pages: Vec<MadePage>,
    /// Where the columns of a section end in their last page (the page and the height), when
    /// a continuous break ends it
    pub(super) region_end: Vec<Option<(usize, f32)>>,
}

/// Cuts the atoms, which stand in the order of the strip
pub(super) fn fold(sects: &Sections, atoms: &[Atom], sect_of: &dyn Fn(&Atom) -> usize) -> Folded {
    let out = Folded {
        strips: Vec::new(),
        atom_strip: vec![0; atoms.len()],
        pages: vec![MadePage { height: sects.page(0).h_mm, top: sects.tops[0], cut: 0.0 }],
        region_end: vec![None; sects.len()],
    };
    let mut f = Folding { sects, atoms, top: sects.tops[0], out };
    let mut to = 0usize;
    for s in 0..sects.len() {
        let from = to;
        to += atoms[from..].iter().take_while(|a| sect_of(a) == s).count();
        // (a section with no text only passes on where the next one starts)
        if from < to {
            f.section(s, from, to);
        }
    }
    f.out
}

struct Folding<'a> {
    sects: &'a Sections,
    atoms: &'a [Atom],
    /// The height in the last page where the text goes on
    top: f32,
    out: Folded,
}

impl Folding<'_> {
    fn add_pages(&mut self, s: usize, count: usize) {
        let page = MadePage { height: self.sects.page(s).h_mm, top: self.sects.tops[s], cut: 0.0 };
        self.out.pages.extend(std::iter::repeat_n(page, count));
        self.top = self.sects.tops[s];
    }

    fn add_strip(&mut self, strip: Strip, end: usize) {
        self.out.atom_strip[strip.first..end].fill(self.out.strips.len());
        self.out.strips.push(strip);
    }

    /// The atoms `from..to` of section `s`
    fn section(&mut self, s: usize, from: usize, to: usize) {
        if from > 0 && (self.sects.new_page[s] || self.atoms[from].pages > 0) {
            self.add_pages(s, self.atoms[from].pages.max(1));
        }
        let (first_page, first_strip) = (self.out.pages.len() - 1, self.out.strips.len());
        if !self.sects.cuts[s] {
            // (the pagination cuts from here on)
            let page = &mut self.out.pages[first_page];
            page.cut = page.cut.min(self.top - BASE_UP_MM);
        }
        self.fill_columns(s, from, to);
        if self.sects.cuts[s] {
            for page in &mut self.out.pages[first_page..] {
                page.cut = page.height;
            }
        }
        if let Some(end_y) = self.sects.next_goes_on(s) {
            if self.sects.page(s).cols() > 1 {
                self.balance(s, first_strip, to, end_y);
            } else if let Some(last) = self.out.strips.last() {
                // one column: the next section goes on below the text
                self.top = last.top + (end_y - last.y0);
            }
        }
    }

    /// Fills one column after the other, each as full as the page allows
    fn fill_columns(&mut self, s: usize, from: usize, to: usize) {
        let (atoms, sects) = (self.atoms, self.sects);
        let (columns, body_top) = (sects.page(s).cols(), sects.tops[s]);
        let first_page = self.out.pages.len() - 1;
        // The height of the notes the sections before this one put on the page it begins in
        let on_first_page = |i: &usize| self.out.strips[self.out.atom_strip[*i]].page == first_page;
        let notes_before: f32 = (0..from).filter(on_first_page).map(|i| atoms[i].room).sum();
        let first_y = if s == 0 { sects.tops[0] } else { sects.starts[s].min(atoms[from].head) };
        let mut col = 0usize;
        let mut at = from;
        while at < to {
            let y0 = if at == from { first_y } else { atoms[at].head };
            let page = self.out.pages.len() - 1;
            let end = if sects.cuts[s] {
                let notes_before = if page == first_page { notes_before } else { 0.0 };
                let heading = if columns == 1 { atoms[at].heading_above } else { 0.0 };
                let room = sects.height(s) - (self.top - body_top) - heading;
                let shy = notes_before > 0.0 || self.top > body_top + 0.01;
                column_end(atoms, at, to, shy, &|k, notes| atoms[k].bottom - y0 > room - foot_room(notes_before + notes) + 0.01)
            } else {
                (at + 1..to).find(|&k| atoms[k].pages > 0 || atoms[k].column).unwrap_or(to)
            };
            if end > at {
                self.add_strip(Strip { page, col, y0, top: self.top, sec: s, first: at }, end);
            }
            if !sects.cuts[s] {
                // the pagination makes the pages of this stretch: it gets all the height it needs
                let low = atoms[at..end].iter().map(|a| a.bottom).fold(y0, f32::max);
                let height = &mut self.out.pages[page].height;
                *height = height.max(self.top + low - y0 + 2.0 * LINE_MM);
            }
            at = end;
            if at == to {
                break;
            }
            let pages = if end > from { atoms[at].pages } else { 0 };
            if pages == 0 && col + 1 < columns {
                col += 1;
            } else {
                self.add_pages(s, pages.max(1));
                col = 0;
            }
        }
    }

    /// Makes the columns of the last page of a section equally high, because the next section goes
    /// on in that page. The strips of section `s` are those from `first_strip` on, `to` is the
    /// atom after its last one, and `end_y` the height where the next section starts
    fn balance(&mut self, s: usize, first_strip: usize, to: usize, end_y: f32) {
        let (atoms, sects) = (self.atoms, self.sects);
        let columns = sects.page(s).cols();
        let page = self.out.pages.len() - 1;
        let on_page = self.out.strips.iter().skip(first_strip).position(|st| st.page == page);
        let first = first_strip + on_page.unwrap_or(0);
        let (top, y0, from) = (self.out.strips[first].top, self.out.strips[first].y0, self.out.strips[first].first);
        let head = |a: usize| if a == from { y0 } else { atoms[a].head };
        let end_of = |k: usize| if k + 1 < to { atoms[k + 1].head } else { end_y };
        // The first atom of each column when the columns are `height` high
        let starts = |height: f32| -> Vec<usize> {
            let mut out = Vec::new();
            let mut at = from;
            while at < to {
                out.push(at);
                at = column_end(atoms, at, to, false, &|k, _| end_of(k) - head(at) > height + 0.01);
            }
            out
        };
        let notes = atoms[from..to].iter().map(|a| a.room).sum::<f32>();
        let highest = sects.height(s) - (top - sects.tops[s]) - foot_room(notes);
        let mut height = ((end_y - y0).max(0.0) / columns as f32).max(1.0);
        let mut got = starts(height);
        while got.len() > columns && height < highest {
            height += 0.25;
            got = starts(height);
        }
        if got.len() <= columns {
            self.out.strips.truncate(first);
            for (col, &a) in got.iter().enumerate() {
                let end = got.get(col + 1).copied().unwrap_or(to);
                self.add_strip(Strip { page, col, y0: head(a), top, sec: s, first: a }, end);
            }
        }
        // The next section goes on below the tallest column
        let strips = &self.out.strips[first..];
        let ends = strips.iter().skip(1).map(|st| st.y0).chain([end_y]);
        let tallest = strips.iter().zip(ends).map(|(st, end)| end - st.y0).fold(0.0f32, f32::max);
        self.top = top + tallest;
        self.out.region_end[s] = Some((page, self.top));
    }
}
