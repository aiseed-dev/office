//! **組版。** 文書を、実フォントの字幅で行に組み、置かれた字の座標を返す。
//!
//! 行頭・行末の禁則、欧文の語中で改行しない、段組み、頁割り。

use crate::columns::{foot_mm, mark_lines};
use crate::font::KanaPalt;
use ttf_parser::Face;

use super::doc::*;

mod lines;
mod para_parts;
mod pass;
mod table;
pub(super) use lines::{break_para, break_para_with};
use para_parts::*;
use pass::layout_pass;
use table::layout_table;

pub struct Metrics<'a> {
    face: Face<'a>,
    upem: f32,
    /// 主の書体の半角の送り(em)の差し替え([`crate::font::half_width_em`])
    half_width: Option<f32>,
    /// **run が名乗る書体ごとの顔**(名前 → 顔。2026-09-08)。run の字の幅は
    /// その書体で測る — 前は主の書体1本で測っていて、run の書体が違う所で
    /// 折れる位置が描く字と合わなかった。無い名前は主の顔で測る。
    others: Vec<RunFace<'a>>,
    /// The `palt` of the main face, when its kana take it ([`Metrics::set_kana_palt`])
    palt: Option<KanaPalt>,
}

/// A face a run names
struct RunFace<'a> {
    name: String,
    face: Face<'a>,
    upem: f32,
    /// 半角の送りの差し替え(名前の印 [`crate::font::HALF_WIDTH_SUFFIX`] から)
    half_width: Option<f32>,
    /// The `palt` of the face, when the name has [`crate::font::PALT_MARK`]
    palt: Option<KanaPalt>,
}

pub(super) const PT_TO_MM: f32 = 25.4 / 72.0;

impl<'a> Metrics<'a> {
    pub fn new(font_data: &'a [u8]) -> Result<Metrics<'a>, String> {
        let face = Face::parse(font_data, 0).map_err(|e| e.to_string())?;
        let upem = face.units_per_em() as f32;
        Ok(Metrics { face, upem, half_width: None, others: Vec::new(), palt: None })
    }

    /// **主の書体の半角の送りを差し替える**(em)。字送りの合う書体が無い機械で、
    /// ＭＳ 明朝の文書をヒラギノで組むときに 0.5 を入れる
    pub fn set_half_width(&mut self, em: Option<f32>) {
        self.half_width = em;
    }

    /// 主の書体に、run が名乗る書体(名前, 実体)を足した形。読めない物は飛ばす
    pub fn with_fonts(font_data: &'a [u8], others: &'a [(String, Vec<u8>)]) -> Result<Metrics<'a>, String> {
        let mut m = Metrics::new(font_data)?;
        for (name, data) in others {
            if let Ok(face) = Face::parse(data, 0) {
                let upem = face.units_per_em() as f32;
                let (_, half_width) = crate::font::split_half_width(name);
                let palt = crate::font::has_palt_mark(name).then(|| KanaPalt::of(&face)).flatten();
                m.others.push(RunFace { name: name.clone(), face, upem, half_width, palt });
            }
        }
        Ok(m)
    }

    /// Takes the `palt` widths of kana for the main face ([`crate::font::kana_palt_wanted`])
    pub fn set_kana_palt(&mut self, wanted: bool) {
        self.palt = wanted.then(|| KanaPalt::of(&self.face)).flatten();
    }

    /// The same for the faces listed under the names the document wrote, which carry no mark
    /// (the faces of headers, footers and text boxes)
    pub fn set_kana_palt_by_name(&mut self) {
        for f in &mut self.others {
            if crate::font::kana_palt_wanted(&f.name) {
                f.palt = KanaPalt::of(&f.face);
            }
        }
    }

    fn named(&self, font: Option<&str>) -> Option<&RunFace<'a>> {
        font.and_then(|n| self.others.iter().find(|f| f.name == n))
    }

    /// 1文字の送り幅(mm)。フォントに無い文字は全角の半分で仮置きする。
    pub fn advance_mm(&self, ch: char, size_pt: f32) -> f32 {
        Self::adv(&self.face, self.upem, ch, size_pt, self.half_width, self.palt.as_ref())
    }

    /// Whether the face the run names (or the main face) has a glyph for `ch`
    pub fn covers(&self, font: Option<&str>, ch: char) -> bool {
        let face = self.named(font).map(|f| &f.face).unwrap_or(&self.face);
        face.glyph_index(ch).is_some()
    }

    /// The advance in the face of that name; the main face when there is no name, or no such
    /// face. A letter the named face lacks is drawn in the main face, so it is measured there
    pub fn advance_for(&self, font: Option<&str>, ch: char, size_pt: f32) -> f32 {
        if let Some(f) = self.named(font) {
            if f.face.glyph_index(ch).is_none() && self.face.glyph_index(ch).is_some() {
                return self.advance_mm(ch, size_pt);
            }
            return Self::adv(&f.face, f.upem, ch, size_pt, f.half_width, f.palt.as_ref());
        }
        self.advance_mm(ch, size_pt)
    }

    /// **The kerning between two letters** (mm, negative closes them up),
    /// from the face the run names. A face whose half-width advance is
    /// replaced ([`crate::font::half_width_em`]) is not kerned: its letters are
    /// set on a fixed pitch
    pub fn kern_for(&self, font: Option<&str>, a: char, b: char, size_pt: f32) -> f32 {
        let (face, half_width) = match self.named(font) {
            Some(f) => (&f.face, f.half_width),
            None => (&self.face, self.half_width),
        };
        if half_width.is_some() {
            return 0.0;
        }
        crate::font::kern_em(face, a, b) * size_pt * PT_TO_MM
    }

    fn adv(face: &Face<'_>, upem: f32, ch: char, size_pt: f32, half_width: Option<f32>, palt: Option<&KanaPalt>) -> f32 {
        // 半角の送りの差し替え(ＭＳ 明朝の 0.5em。[`crate::font::half_width_em`])
        if let Some(em) = half_width {
            if (' '..='~').contains(&ch) {
                return em * size_pt * PT_TO_MM;
            }
        }
        let adv = face
            .glyph_index(ch)
            .and_then(|g| face.glyph_hor_advance(g))
            .map(|a| (i32::from(a) + palt.map_or(0, |p| p.adjustment(ch).1)) as f32 / upem)
            .unwrap_or(0.5);
        adv * size_pt * PT_TO_MM
    }
}

// The rules for the characters that may not begin or end a line are
// `KinsokuRules` (doc.rs); the default is ECMA-376 17.3.1.16's standard list.

/// **約物の詰められる空き**(左, 右。mm)。Word の「句読点の詰め」
/// (`w:characterSpacingControl="compressPunctuation"`)の分です。
///
/// Word の PDF で測った決め(2026-09-09、岐阜労働局の様式。12pt の行で
/// 行長を 6.8pt 超えた行は、「、（）」を 1.7pt ずつ、「・」を両側 0.85pt ずつ
/// 詰めていた。もう1字足すと 18.8pt 要るが、Word はそこで折った):
///
/// * 閉じる約物(、。，．）」』】)は右の空きを、開く約物(（「『【)は左の
///   空きを、字幅の **1/4 まで**詰める(空きそのものは字幅の半分ある)
/// * 中に寄る約物(・：；)は両側を 1/8 ずつ
/// * 詰めるのは足りない分だけで、約物どうしは同じ割合で詰める
pub(super) fn squeeze_room(c: char, w: f32) -> (f32, f32) {
    const CLOSING: &str = "、。，．）」』】〕〉》〙〗";
    const OPENING: &str = "（「『【〔〈《〘〖";
    const MIDDLE: &str = "・：；";
    if CLOSING.contains(c) {
        (0.0, w / 4.0)
    } else if OPENING.contains(c) {
        (w / 4.0, 0.0)
    } else if MIDDLE.contains(c) {
        (w / 8.0, w / 8.0)
    } else {
        (0.0, 0.0)
    }
}

/// 表の罫線の太さ(pt)。docx の既定 `w:sz="4"`(1/8pt 単位)
pub const BORDER_PT: f32 = 0.5;

/// 行に入っている約物の、詰められる空きの合計(mm)
pub(super) fn squeeze_total(cells: &[Cell]) -> f32 {
    cells.iter().map(|c| { let (l, r) = squeeze_room(c.ch, c.w_mm); l + r }).sum()
}

/// **行長に収まるよう約物を詰める。** 字の幅の合計が `avail` を超えて
/// いれば、超えた分を約物の空きから同じ割合で引きます。字の幅(`w_mm`)を
/// 縮め、左へ寄せる分を `x_mm` に(負の値で)置きます — 並べるのは
/// [`line_up`] です。詰めた後の幅の合計を返します
pub(super) fn squeeze_line(cells: &mut [Cell], avail: f32, squeeze: bool) -> f32 {
    let w: f32 = cells.iter().map(|c| c.w_mm).sum();
    let room_mm = if squeeze { squeeze_total(cells) } else { 0.0 };
    let ratio = if w > avail && room_mm > 0.0 { ((w - avail) / room_mm).min(1.0) } else { 0.0 };
    let mut sum = 0.0f32;
    for c in cells.iter_mut() {
        let (l, r) = squeeze_room(c.ch, c.w_mm);
        let (l, r) = (l * ratio, r * ratio);
        c.x_mm = -l;
        c.w_mm -= l + r;
        sum += c.w_mm;
    }
    sum
}

/// [`squeeze_line`] の後で、`x0` から `gap` の字間で字を並べる(開く約物は
/// 寄せた分だけ左に出る)
pub(super) fn line_up(cells: &mut [Cell], x0: f32, gap: f32) {
    let mut x = x0;
    for c in cells.iter_mut() {
        c.x_mm += x;
        x += c.w_mm + gap;
    }
}

/// **Where a justified line of an odt takes its room from**: how many shares of it each cell has
/// after it. MEASURED on LibreOffice 26.8.3.1 (2026-12-26, 16 kinds of text): an East Asian
/// character has one (Hangul too), and so has a space, and the last letter of a Western word that
/// stands before East Asian text. The letters of a word have none, nothing before the last tab
/// has, and nothing after the last letter (`end`)
fn odf_shares(cells: &[Cell], end: usize) -> Vec<u8> {
    let mut b = [0u8; 4];
    let each: Vec<(String, bool)> = cells.iter().map(|c| (c.ch.encode_utf8(&mut b).to_string(), c.fmt.hint_ea)).collect();
    let asian: Vec<bool> = crate::font::odf_pieces(&each.iter().map(|(t, h)| (t.as_str(), *h)).collect::<Vec<_>>())
        .into_iter()
        .map(|p| p.first().is_some_and(|(_, a)| *a))
        .collect();
    let from = cells.iter().rposition(|c| c.ch == '\t').map_or(0, |i| i + 1);
    (0..cells.len())
        .map(|i| {
            if i < from || i + 1 >= end {
                0
            } else if asian[i] {
                1
            } else {
                u8::from(cells[i].ch == ' ') + u8::from(asian[i + 1])
            }
        })
        .collect()
}

/// **A line of an odt set to its width** ([`odf_shares`]): `room` is what the line lacks in mm,
/// or what it has too much when its spaces shrink. One last character that hangs past the margin
/// is not counted
fn odf_spread(cells: &mut [Cell], x0: f32, avail: f32, may_shrink: bool, kinsoku_rules_here: &KinsokuRules) {
    // (Blanks past the margin do not count)
    let ends = |c: &Cell| matches!(c.ch, ' ' | '\n') || may_shrink && c.ch == '\u{3000}';
    let mut end = cells.iter().rposition(|c| !ends(c)).map_or(0, |i| i + 1);
    let mut room = avail - cells[..end].iter().map(|c| c.w_mm).sum::<f32>();
    if room < 0.0 && end > 1 && kinsoku_rules_here.hangs(cells[end - 1].ch) {
        end -= 1;
        room += cells[end].w_mm;
    }
    if !may_shrink {
        room = room.max(0.0);
    }
    let shares = odf_shares(cells, end);
    let all: f32 = shares.iter().map(|n| f32::from(*n)).sum();
    let gap = if all > 0.0 { room / all } else { 0.0 };
    // (In a piece of text of one look the gaps are whole twentieths of a point, and what they
    // leave stands at its end)
    let unit = PT_TO_MM / 20.0;
    let whole = (gap / unit + 0.001).floor() * unit;
    let (mut x, mut left) = (x0, 0.0);
    for i in 0..cells.len() {
        let n = f32::from(shares[i]);
        cells[i].x_mm += x;
        x += cells[i].w_mm + whole * n;
        left += (gap - whole) * n;
        if cells.get(i + 1).is_none_or(|b| b.fmt != cells[i].fmt || b.font != cells[i].font || b.size_pt != cells[i].size_pt) {
            x += left;
            left = 0.0;
        }
    }
}

/// Puts the numbers in the place of the marks of the page number fields. In an odt a number stays
/// a piece of its own (`own`), so the spaces beside it are half an em wide ([`crate::font::odf_even_spaces`];
/// LibreOffice 26.8.3.1, 2026-12-26)
fn put_page_numbers(runs: &mut Vec<Run>, num: &str, tot: &str, own: bool) {
    let mark = |c: char| c == PAGE_MARK || c == PAGES_MARK;
    if !runs.iter().any(|r| r.text.contains(mark)) {
        return;
    }
    *runs = std::mem::take(runs)
        .into_iter()
        .flat_map(|r| {
            if !own || !r.text.contains(mark) {
                return vec![Run { text: r.text.replace(PAGE_MARK, num).replace(PAGES_MARK, tot), ..r }];
            }
            // (`split_inclusive` gives "- " + mark, " / " + mark, " -")
            r.text
                .split_inclusive(mark)
                .flat_map(|t| {
                    let text = t.trim_end_matches(mark);
                    let digits = t[text.len()..].replace(PAGE_MARK, num).replace(PAGES_MARK, tot);
                    let mut field = Run { text: digits, ..r.clone() };
                    // The rise it has anyway makes it differ from the text beside it
                    if !field.fmt.superscript && !field.fmt.subscript {
                        field.fmt.rise_pt = Some(0.0);
                    }
                    [Run { text: text.to_string(), ..r.clone() }, field]
                })
                .filter(|r| !r.text.is_empty())
                .collect()
        })
        .collect();
}

/// Whether the characters of the paragraph of an odt stand on the character grid. The
/// spaces of its justified lines do not shrink (LibreOffice 26.8.3.1, 2026-12-26)
fn on_char_grid(p: &Paragraph, text_of: f32) -> bool {
    text_of != 0.0 && crate::font::odf_lines() && p.snaps_to_grid()
}

/// How much a justified line of an odt may be too long before `next`, its spaces shrinking for it.
/// MEASURED on LibreOffice 26.8.3.1 (2026-12-26, lines of 1 to 6 spaces in steps of 0.5pt): half
/// of the spaces that are half an em wide, 0.4 of the ones of a Western face, on the last line of
/// the paragraph too, as long as they stand in the same piece of text (one look, one script) as
/// what comes next. When some do not, the others add little to the first: 2.6, 3.1, 3.6, 4.1 and
/// 5.6pt were still taken with 1, 2, 3, 6 and 15 spaces of 6pt. The limits a style states (`loext:word-spacing-minimum`) change nothing
fn odf_give(line: &[Cell], next: &Tok) -> f32 {
    let (Tok::One(ch, _, size, fmt, font, _) | Tok::Space(ch, _, size, fmt, font, _)) = next else {
        let Tok::Word(cs, size, fmt, font) = next else { return 0.0 };
        return odf_give_before(line, cs.first().map_or(' ', |c| c.0), *size, fmt, font);
    };
    odf_give_before(line, *ch, *size, fmt, font)
}

fn odf_give_before(line: &[Cell], ch: char, size: f32, fmt: &CharFormat, font: &Option<String>) -> f32 {
    let share = |c: &Cell| c.w_mm * if c.w_mm > c.size_pt * PT_TO_MM * 0.45 { 0.5 } else { 0.4 };
    let script = crate::font::odf_script(ch);
    let same = |c: &&Cell| {
        let s = crate::font::odf_script(c.ch);
        c.size_pt == size && c.font == *font && c.fmt == *fmt && (s.is_none() || script.is_none() || s == script)
    };
    let own = line.len() - line.iter().rev().take_while(same).count();
    let spaces = |cells: &[Cell]| cells.iter().filter(|c| c.ch == ' ').map(share).collect::<Vec<f32>>();
    let all = spaces(line);
    if all.len() == spaces(&line[own..]).len() {
        return all.iter().sum();
    }
    all[0] * (all.len() as f32).powf(0.27)
}

// ---------- 行組み ----------

/// 改行の単位。CJKは1字ずつ、欧文は語ごと(語中では折らない)。
#[derive(Debug)]
pub(super) enum Tok {
    // (字, 幅mm, サイズpt, 書式, 書体, バイト位置)
    One(char, f32, f32, CharFormat, Option<String>, usize),
    // (字と幅と位置の列, サイズpt, 書式, 書体)
    Word(Vec<(char, f32, usize)>, f32, CharFormat, Option<String>),
    // (字, 幅mm, サイズpt, 書式, 書体, バイト位置)。
    // **字も持ちます**(2026-08-30)。前は半角スペースに置き替えていましたが、
    // 紙に出すとき字を繋げて1つの塊で書くので、**送りは書体の半角の幅**に
    // なります。全角スペース(U+3000)で字下げした文書が、1字あたり
    // 12pt のはずが 3.48pt になっていました(内閣府の告知書、9字で 76.7pt)。
    // バイト位置も全角は3バイトなので、半角に替えると数が合いません
    Space(char, f32, f32, CharFormat, Option<String>, usize),
}

pub(super) fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// **The ASCII punctuation that stays with the word before it.**
///
/// A full stop after a letter is no place to break a line (Unicode UAX #14
/// gives no break opportunity there), and Word carries the whole of
/// "quickly." to the next line. We cut the word before the stop and let the
/// stop hang past the margin with the Japanese 追い込み rule, which is for
/// 、。」 and the like (JIS X 4051), not for a Latin sentence: the third
/// page of Word's business plan template 8989d4b5 ended 2.6pt into the
/// right margin and carried one word more than Word on that line
/// (2026-09-21).
fn sticks_to_word(c: char) -> bool {
    matches!(c, ',' | '.' | ':' | ';' | '?' | '!' | ')' | ']' | '}' | '>' | '%')
}

/// 注の通し番号。**脚注と文末脚注は別々に数える** — docx が
/// `footnotes.xml` と `endnotes.xml` を別に番号付けするのと同じで、
/// 1本の連番にすると脚注が「1・3」文末脚注が「2・4」と飛んで見える
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NoteCount {
    pub foot: usize,
    pub end: usize,
    pub foot_fmt: NoteNumFmt,
    pub end_fmt: NoteNumFmt,
}

impl NoteCount {
    fn of(doc: &Document) -> NoteCount {
        NoteCount { foot: 0, end: 0,
                    foot_fmt: doc.footnote_fmt, end_fmt: doc.endnote_fmt }
    }
    /// 次の番号を1つ進めて、その書式の字にする
    fn next(&mut self, endnote: bool) -> String {
        if endnote {
            self.end += 1;
            self.end_fmt.label(self.end)
        } else {
            self.foot += 1;
            self.foot_fmt.label(self.foot)
        }
    }
}

/// **The size of a superscript or subscript letter** (pt), from the run's.
///
/// ECMA-376 Part 1, 17.3.2.42 vertAlign says only that the text is made
/// smaller and raised or lowered, so the sizes Word uses are taken. Measured
/// in Word 16.0.20430's PDFs (2026-10-12): 0.6 of the size in an East Asian
/// face (Yu Gothic, Yu Mincho, BIZ UDP Mincho) and 0.65 in a Latin one (Arial,
/// Times New Roman), on whole half points (10.5pt gives 6.5pt and 7pt, 12pt
/// gives 7pt and 8pt)
pub fn raised_size_pt(size_pt: f32, east_asian: bool) -> f32 {
    let k = if east_asian { 0.6 } else { 0.65 };
    ((size_pt * k * 2.0).round() / 2.0).max(1.0)
}

/// The size of a superscript or subscript letter of an odt against the run's: the 58% that
/// LibreOffice writes for both (`style:text-position="super 58%"`), the only one the writer knows
const ODF_RAISED: f32 = 0.58;

/// **How far a raised letter of an odt stands above the baseline** (points, below it for a
/// subscript), in a face and at the size of the run. MEASURED on LibreOffice 26.8.3.1 (2026-12-26)
/// in ten faces at 10.5, 12 and 20pt: a superscript keeps the top of the line (what the smaller
/// size takes off the ascent), a subscript its foot
fn odf_rise_pt(font: Option<&str>, size_pt: f32, up: bool) -> Option<f32> {
    let down = crate::font::line_descent_em(font)?;
    let em = if up { crate::font::empty_line_em(font)? - down } else { -down };
    Some(em * (1.0 - ODF_RAISED) * size_pt)
}

/// **How far a superscript (up) or subscript (down, negative) letter sits
/// from the baseline** (mm), from its own reduced size.
///
/// Word moved BIZ UDP Mincho Medium at 10.5pt (6.5pt letters) up 3.9pt and
/// down 1.6pt (2026-10-12): 0.6 and 0.25 of the reduced size. Other faces
/// move a little more or less (0.33 to 0.42 and 0.04 to 0.21 of the full
/// size); officework's own default face is followed
pub fn raised_rise_mm(fmt: &CharFormat, size_pt: f32) -> f32 {
    if let Some(rise) = fmt.rise_pt {
        rise * PT_TO_MM
    } else if fmt.superscript {
        size_pt * 0.6 * PT_TO_MM
    } else if fmt.subscript {
        -size_pt * 0.25 * PT_TO_MM
    } else {
        0.0
    }
}

/// **`EQ \o\ad(text, pad)` drawn as Word draws it**: the text spread over the
/// width of the pad, as `w:fitText` spreads a run ([`fit_text`]). The standard
/// does not define EQ (ECMA-376 17.16.5 does not list it); the form is the
/// one of Japanese government forms, which use it to distribute a heading such
/// as "商号又は名称" over six full-width characters. The width is that of the
/// pad's characters in the face and size of the text, or the text's own
/// natural width when that is wider. Returns the paragraph with the runs
/// of each such field fitted, or `None` when it holds none.
fn eq_fitted(p: &Paragraph, m: &Metrics, base: f32, text_of: f32) -> Option<Paragraph> {
    if p.fields.is_empty() {
        return None;
    }
    let eqs: Vec<(crate::field::FieldSpan, crate::field::EqDistribute)> = p
        .field_spans()
        .into_iter()
        .filter(|s| !s.has_result && s.to > s.from)
        .filter_map(|s| crate::field::EqDistribute::parse(&s.instr).map(|e| (s, e)))
        .collect();
    if eqs.is_empty() {
        return None;
    }
    let mut q = p.clone();
    q.fields.clear();
    for (k, (sp, eq)) in eqs.iter().enumerate() {
        let (head, rest) = split_runs(&q.runs, sp.from);
        let (mid, tail) = split_runs(&rest, sp.to - sp.from);
        let Some(first) = mid.first() else { continue };
        let size = first.pt(base);
        let font = first.font.as_deref();
        // The grid adds its space to every character of the pad and of the
        // text, as it does to the text drawn (Word 16.0.20527: six full-width
        // spaces at 12pt and charSpace 4096 are 78.0pt, not 72pt)
        let grid = if text_of != 0.0 && p.snaps_to_grid() { text_of } else { 0.0 };
        let adv = |c: char| m.advance_for(font, c, size) + if c.is_control() { 0.0 } else { grid };
        let pad_mm: f32 = eq.pad.chars().map(adv).sum();
        let text_mm: f32 = mid
            .iter()
            .map(|r| {
                r.text
                    .chars()
                    .map(|c| m.advance_for(r.font.as_deref(), c, r.pt(base)) + r.fmt.spacing_pt * PT_TO_MM
                        + if c.is_control() { 0.0 } else { grid })
                    .sum::<f32>()
            })
            .sum();
        let width_mm = pad_mm.max(text_mm);
        let twips = (width_mm / 25.4 * 72.0 * 20.0).round() as i32;
        let mut runs = head;
        for mut r in mid {
            r.fmt.fit_text = Some(FitText { width_twips: twips, id: Some(-1000 - k as i64) });
            runs.push(r);
        }
        runs.extend(tail);
        q.runs = runs;
    }
    Some(q)
}

/// How far left of the text area the change bar of a tracked change stands (mm)
pub const REV_BAR_MM: f32 = 3.0;

#[cfg(test)]
pub(super) fn tokenize(
    p: &Paragraph, m: &Metrics, notes: &mut NoteCount, base: f32, text_of: f32,
) -> (Vec<Tok>, std::collections::HashMap<usize, f32>) {
    let (toks, kerns, _) = tokenize_odf(p, m, notes, base, text_of, false);
    (toks, kerns)
}

/// [`tokenize`] for either kind of source. `odf` sets the space between East
/// Asian text and Latin letters the way LibreOffice does (see [`auto_space`]);
/// the third result holds the width of that space for each byte offset, which
/// is also part of `kerns`
pub(super) fn tokenize_odf(
    p: &Paragraph, m: &Metrics, notes: &mut NoteCount, base: f32, text_of: f32, odf: bool,
) -> (Vec<Tok>, std::collections::HashMap<usize, f32>, std::collections::HashMap<usize, f32>) {
    if let Some(q) = eq_fitted(p, m, base, text_of) {
        return tokenize_odf(&q, m, notes, base, text_of, odf);
    }
    let mut out = Vec::new();
    let mut kerns = std::collections::HashMap::new();
    // 段落の頭からのバイト位置。run をまたいで通しで数える
    let mut off = 0usize;
    // **Tracked changes** ([`crate::revision`]): the runs of deleted text are
    // put in at their places, and inserted and deleted runs carry the colour
    // and the underline or the strike of the change. The deleted text is not
    // part of the text of the paragraph, so it takes no byte offsets: its
    // characters have the offset of the character that follows
    let shown = p.display_runs();
    let items: Vec<(&Run, bool)> = match &shown {
        Some(v) => v.iter().map(|(r, g)| (r, *g)).collect(),
        None => p.runs.iter().map(|r| (r, false)).collect(),
    };
    // The character grid of an odt widens East Asian text only (MEASURED on LibreOffice 26.8.3.1,
    // 2026-12-26: letters, digits and the spaces after them keep their advance)
    let pieces = crate::font::odf_lines()
        .then(|| crate::font::odf_pieces(&items.iter().map(|(r, _)| (r.text.as_str(), r.fmt.hint_ea)).collect::<Vec<_>>()));
    // The spaces that are half an em wide ([`crate::font::odf_even_spaces`])
    let mut even = pieces
        .as_ref()
        .and_then(|p| {
            let same = |a: &Run, b: &Run| a.font == b.font && a.size_pt == b.size_pt && a.fmt == b.fmt;
            let joined: Vec<bool> = (0..items.len()).map(|k| k > 0 && same(items[k - 1].0, items[k].0)).collect();
            crate::font::odf_even_spaces(p, &joined)
        })
        .map(|v| v.into_iter());
    let mut asian = pieces.filter(|_| text_of != 0.0).map(|pieces| {
        pieces.into_iter().map(|v| v.into_iter().flat_map(|(t, a)| vec![a; t.chars().count()]).collect::<Vec<bool>>()).collect::<Vec<_>>().into_iter()
    });
    for (run, gone) in items {
        let asian: Option<Vec<bool>> = asian.as_mut().map(|v| v.next().unwrap_or_default());
        let even: Option<Vec<bool>> = even.as_mut().map(|v| v.next().unwrap_or_default());
        // 無指定(None)はここで文書の既定に解く — Tok/Cell は紙面の産物なので
        // 解決済みの数を持つ(模型の Option を紙面まで運ばない)
        let rpt = run.pt(base);
        let raised = run.fmt.superscript || run.fmt.subscript;
        let odt = crate::font::odf_lines();
        let mut own;
        let run = if odt && (raised || run.fmt.footnote.is_some()) {
            own = run.clone();
            own.fmt.rise_pt = odf_rise_pt(run.font.as_deref(), rpt, !run.fmt.subscript);
            &own
        } else {
            run
        };
        // A superscript or subscript run is set smaller ([`raised_size_pt`]);
        // a note mark has its own size below
        let rpt = if raised && odt && run.fmt.footnote.is_none() {
            rpt * ODF_RAISED
        } else if raised && run.fmt.footnote.is_none() {
            raised_size_pt(rpt, m.covers(run.font.as_deref(), '日'))
        } else {
            rpt
        };
        // 脚注の印。**番号は出てくる順**(id の数ではない)に振る。
        // 箇条書きの印と同じで**本文の字ではない**ので、
        // off は動かさない — 動かすとカーソルが本文とずれる
        if let Some(fr) = &run.fmt.footnote {
            let label = notes.next(fr.endnote);
            let size = rpt * if odt { ODF_RAISED } else { 0.7 };
            let mut fmt = run.fmt.clone();
            fmt.superscript = true;
            for ch in label.chars() {
                out.push(Tok::One(ch, m.advance_for(run.font.as_deref(), ch, size), size,
                                  fmt.clone(), run.font.clone(), off));
            }
            continue;
        }
        // **字間**(`w:rPr` の `w:spacing`)。1文字ごとに足します
        let free_w = run.fmt.spacing_pt * PT_TO_MM;
        // **文字グリッド**(2026-09-09)。全角の字は升の幅で送る(字間の指定より強い)
        let grid_step = if text_of != 0.0 && p.snaps_to_grid() { text_of } else { 0.0 };
        // 文字の横倍率(`w:w`)。字送りをその倍率にする
        let w_ratio = if run.fmt.w_pct > 0.0 { run.fmt.w_pct / 100.0 } else { 1.0 };
        let step_of = |ch: char, grid_step: f32| {
            let natural_h = (m.advance_for(run.font.as_deref(), ch, rpt) * w_ratio + free_w).max(0.0);
            if grid_step != 0.0 && !ch.is_control() {
                // The grid's space is added to every character, a half-width
                // letter or space too, whatever the size (ECMA-376 17.6.5
                // charSpace; Word 16.0.20527 gave 8.0pt for a 6pt letter and
                // 14.0pt for a 12pt one at charSpace 8192, 2026-11-04)
                (natural_h + grid_step).max(0.0)
            } else {
                natural_h
            }
        };
        let mut word: Vec<(char, f32, usize)> = Vec::new();
        let mut letter_iter = run.text.chars().peekable();
        // **Font kerning** (`w:kern`, ECMA-376 17.3.2.19): from the size it
        // names up, a letter's advance takes the face's kerning with the
        // next letter of the run. Word applies the `kern` feature of the
        // face: Hiragino Sans W3 closes "と" and "を" by 0.03 em, and a line
        // of the tensho letter that fits in Word by 0.0pt broke a letter
        // early here (2026-09-29). Capitals and a character grid are not
        // kerned (not measured)
        let kern_on = run.fmt.kern.is_some_and(|t| rpt >= t) && !run.fmt.caps && grid_step == 0.0;
        let mut nth = 0usize;
        while let Some(old_one) = letter_iter.next() {
            let grid_step = if asian.as_ref().is_some_and(|v| v.get(nth) == Some(&false)) { 0.0 } else { grid_step };
            // What a space that is half an em wide has over the one of the face
            let more = if even.as_ref().is_some_and(|v| v.get(nth) == Some(&true)) {
                rpt * PT_TO_MM / 2.0 - m.advance_for(run.font.as_deref(), ' ', rpt) * w_ratio
            } else {
                0.0
            };
            nth += 1;
            // `w:caps` draws the text in capitals; the model keeps the
            // original case and the byte offsets stay those of the original
            // character (one lower-case letter can become two capitals)
            let upper: Vec<char> = if run.fmt.caps { old_one.to_uppercase().collect() } else { vec![old_one] };
            let ch = upper[0];
            let kern = match letter_iter.peek() {
                Some(&next) if kern_on && !matches!(old_one, '\t' | '\n') && !matches!(next, '\t' | '\n') => {
                    m.kern_for(run.font.as_deref(), old_one, next, rpt) * w_ratio
                }
                _ => 0.0,
            };
            if kern != 0.0 && !gone {
                kerns.insert(off, kern);
            }
            // The grid's extra space is part of the advance too: note it, so
            // the print ends a stretch of text after the character and the
            // next one stands where the layout put it
            if grid_step != 0.0 && !ch.is_control() && !gone {
                *kerns.entry(off).or_insert(0.0) += grid_step;
            }
            if more != 0.0 && !gone {
                *kerns.entry(off).or_insert(0.0) += more;
            }
            let step_of = |c: char| step_of(c, grid_step) + kern + more;
            // **A slash follows the Unicode line breaking rules** (UAX #14),
            // not Word. It stays with the word before it, since LB13 allows
            // no break before it, and a line may break after it:
            // "licenses/" | "permits". Word keeps "licenses/permits" whole,
            // and this engine does not copy that (decided 2026-09-23).
            // Between digits ("1/2", "2026/09/23") there is no break after
            // it either (LB25), and "//" stays together (LB13 again)
            if ch == '/' && !word.is_empty() {
                for c in upper {
                    word.push((c, step_of(c), off));
                }
                if !gone { off += old_one.len_utf8(); }
                let number_of = word.iter().all(|(c, ..)| c.is_ascii_digit() || matches!(c, '/' | '.' | ','));
                let continues = match letter_iter.peek() {
                    Some('/') => true,
                    Some(n) => number_of && n.is_ascii_digit(),
                    None => false,
                };
                if !continues {
                    out.push(Tok::Word(std::mem::take(&mut word), rpt, run.fmt.clone(), run.font.clone()));
                }
                continue;
            }
            if is_word_char(ch) || (!word.is_empty() && sticks_to_word(ch)) {
                for c in upper {
                    word.push((c, step_of(c), off));
                }
                if !gone { off += old_one.len_utf8(); }
                continue;
            }
            if !word.is_empty() {
                out.push(Tok::Word(std::mem::take(&mut word), rpt, run.fmt.clone(),
                                   run.font.clone()));
            }
            if ch == ' ' || ch == '\u{3000}' {
                out.push(Tok::Space(ch, step_of(ch), rpt,
                                    run.fmt.clone(), run.font.clone(), off));
            } else {
                out.push(Tok::One(ch, step_of(ch), rpt,
                                  run.fmt.clone(), run.font.clone(), off));
            }
            if !gone { off += old_one.len_utf8(); }
        }
        if !word.is_empty() {
            out.push(Tok::Word(word, rpt, run.fmt.clone(), run.font.clone()));
        }
    }
    let mut auto_gaps = std::collections::HashMap::new();
    auto_space(p, &mut out, &mut kerns, odf, &mut auto_gaps);
    fit_text(&mut out, &mut kerns);
    if crate::font::odf_lines() {
        border_room(&mut out, &mut kerns);
    }
    inline_widths(p, &mut out, &mut kerns);
    // `w:wordWrap` off (ECMA-376 17.3.1.45): a line may break between any
    // two characters, so a word is as many tokens as it has letters
    if p.flags.break_in_word() {
        let mut parts = Vec::with_capacity(out.len());
        for t in out {
            match t {
                Tok::Word(cs, s, f, ft) => {
                    for (c, w, o) in cs {
                        parts.push(Tok::One(c, w, s, f.clone(), ft.clone(), o));
                    }
                }
                t => parts.push(t),
            }
        }
        out = parts;
    }
    (out, kerns, auto_gaps)
}

/// **The width of a picture in the line** goes into the advance of the
/// character before it, and is noted with the kerning like the automatic
/// space, so the line breaks with the picture's width and the print starts a
/// new stretch of text after that character. The picture is drawn at the
/// right edge of the character ([`put_mid_images`]).
fn inline_widths(p: &Paragraph, out: &mut [Tok], kerns: &mut std::collections::HashMap<usize, f32>) {
    for im in p.images.iter().chain(p.images_new.iter()) {
        if !is_mid_image(p, im) {
            continue;
        }
        // The last character before the picture's place
        let mut at: Option<(usize, Option<usize>)> = None;
        for (ti, t) in out.iter().enumerate() {
            match t {
                Tok::One(_, _, _, _, _, o) | Tok::Space(_, _, _, _, _, o) => {
                    if *o < im.off {
                        at = Some((ti, None));
                    }
                }
                Tok::Word(cs, ..) => {
                    for (ci, (_, _, o)) in cs.iter().enumerate() {
                        if *o < im.off {
                            at = Some((ti, Some(ci)));
                        }
                    }
                }
            }
        }
        let Some((ti, ci)) = at else { continue };
        let o = match (&mut out[ti], ci) {
            (Tok::One(c, w, _, _, _, o) | Tok::Space(c, w, _, _, _, o), None) => {
                // A line break drops the width
                if *c == '\n' {
                    continue;
                }
                *w += im.w_mm;
                *o
            }
            (Tok::Word(cs, ..), Some(ci)) => {
                cs[ci].1 += im.w_mm;
                cs[ci].2
            }
            _ => continue,
        };
        *kerns.entry(o).or_insert(0.0) += im.w_mm;
    }
}

/// **The border round text takes room at both its ends in an odt**: its line and its padding stand
/// between the letters (MEASURED on LibreOffice 26.8.3.1, 2026-12-26: 0.5pt at each end for a line
/// of 0.51pt, 2.25pt for one of 2.25pt, 3.3pt with a padding of 0.1cm more). The room goes into the
/// advance of the last letter and of the one before the first
fn border_room(out: &mut [Tok], kerns: &mut std::collections::HashMap<usize, f32>) {
    let edge = |t: &Tok| match t {
        Tok::One(_, _, _, f, ..) | Tok::Space(_, _, _, f, ..) | Tok::Word(_, _, f, _) => f.border(),
    };
    if out.iter().all(|t| edge(t).is_none()) {
        return;
    }
    let looks: Vec<_> = out.iter().map(edge).collect();
    for (k, t) in out.iter_mut().enumerate() {
        let next = looks.get(k + 1).cloned().flatten();
        if looks[k] == next {
            continue;
        }
        let room: f32 = [&looks[k], &next].into_iter().flatten().map(|b| (b.w_pt + b.pad_pt) * PT_TO_MM).sum();
        let (w, off) = match t {
            Tok::One(_, w, _, _, _, off) | Tok::Space(_, w, _, _, _, off) => (w, *off),
            Tok::Word(cs, ..) => match cs.last_mut() {
                Some((_, w, off)) => (w, *off),
                None => continue,
            },
        };
        *w += room;
        *kerns.entry(off).or_insert(0.0) += room;
    }
}

/// **A run fit into a width** (`w:fitText`, ECMA-376 17.3.2.14, and
/// `EQ \o\ad`): the characters of the run, or of the runs that follow each
/// other with the same id, are spread (or drawn together) so that all of them
/// together take `w:val` twips. Word puts the first character at the left
/// edge and the last one at the right edge and shares the rest equally
/// between the characters, so the extra is (width - natural width) divided by
/// (characters - 1) and nothing follows the last character. A single
/// character stands at the left edge and the space is left after it, so the
/// text that follows still starts at the end of the width (Word 16.0.20527,
/// 2026-11-04: 所在地 in 63pt at 0, 26.3 and 52.6). The width is put in the
/// advance and noted with the kerning, as for the automatic space, so the PDF
/// and the screen start a new stretch of text after each character
fn fit_text(out: &mut [Tok], kerns: &mut std::collections::HashMap<usize, f32>) {
    let ft_of = |t: &Tok| match t {
        Tok::One(_, _, _, f, ..) | Tok::Space(_, _, _, f, ..) | Tok::Word(_, _, f, _) => f.fit_text,
    };
    let mut i = 0;
    while i < out.len() {
        let Some(first) = ft_of(&out[i]) else {
            i += 1;
            continue;
        };
        // The group: the tokens that follow with the same id (no id: the same width)
        let mut j = i + 1;
        while j < out.len() {
            match ft_of(&out[j]) {
                Some(f) if f.id == first.id && (first.id.is_some() || f.width_twips == first.width_twips) => j += 1,
                _ => break,
            }
        }
        let n: usize = out[i..j].iter().map(|t| match t {
            Tok::Word(cs, ..) => cs.len(),
            _ => 1,
        }).sum();
        let natural: f32 = out[i..j].iter().map(|t| match t {
            Tok::One(_, w, ..) | Tok::Space(_, w, ..) => *w,
            Tok::Word(cs, ..) => cs.iter().map(|(_, w, _)| *w).sum(),
        }).sum();
        let target = first.width_twips as f32 / 20.0 * 25.4 / 72.0;
        if n > 0 && target > 0.0 {
            // One character keeps the whole extra after it; with more, the
            // last one gets none and the others share it
            let gaps = if n > 1 { n - 1 } else { 1 };
            let extra = (target - natural) / gaps as f32;
            let mut at = 0usize;
            for t in &mut out[i..j] {
                match t {
                    Tok::One(_, w, _, _, _, o) | Tok::Space(_, w, _, _, _, o) => {
                        if at < gaps {
                            *w += extra;
                            *kerns.entry(*o).or_insert(0.0) += extra;
                        }
                        at += 1;
                    }
                    Tok::Word(cs, ..) => {
                        for (_, w, o) in cs.iter_mut() {
                            if at < gaps {
                                *w += extra;
                                *kerns.entry(*o).or_insert(0.0) += extra;
                            }
                            at += 1;
                        }
                    }
                }
            }
        }
        i = j;
    }
}

/// **The automatic space between East Asian text and Latin letters
/// (`w:autoSpaceDE`) or digits (`w:autoSpaceDN`).**
///
/// ECMA-376 Part 1, 17.3.1.2 and 17.3.1.3: on unless the paragraph or its
/// style turns it off, with "sufficient" spacing and no amount. Word adds a
/// quarter of the letter's size between a kanji or kana and a half-width
/// letter or digit, and none next to punctuation, symbols ("%", brackets,
/// "-", ".", "。", "〜") or full-width digits (measured in Word 16.0.20430's
/// PDFs, 2026-10-12: "2026[0.25]年[0.25]8[0.25]月", "A[0.25]社", "3%増").
/// The space goes on the left letter's advance and is noted with the
/// kerning, so the PDF and the screen start a new stretch after it
///
/// **ODF** (`odf`, LibreOffice's `style:text-autospace="ideograph-alpha"`): the
/// space is a fifth of the size of the character on its left, whichever it is
/// (measured in LibreOffice 25.2's PDFs, 2026-11-05: 2.4pt at 12pt, 4pt after a
/// 20pt kanji, 2pt after a 10pt letter). It stands between kana, kanji and the
/// half-width kana on one side and Latin, Greek and Cyrillic letters or digits
/// on the other; ASCII signs, "%", brackets and the full-width signs have none.
/// The width is also put in `gaps`, since a line does not count it at its end
fn auto_space(p: &Paragraph, out: &mut [Tok], kerns: &mut std::collections::HashMap<usize, f32>,
              odf: bool, gaps: &mut std::collections::HashMap<usize, f32>) {
    let de = p.auto_space_de.unwrap_or(true);
    let dn = p.auto_space_dn.unwrap_or(true);
    if !de && !dn {
        return;
    }
    // (token, letter in a word or usize::MAX, letter, size, byte offset)
    let mut seq: Vec<(usize, usize, char, f32, usize)> = Vec::new();
    for (ti, t) in out.iter().enumerate() {
        match t {
            // A note mark is not text of the paragraph
            Tok::One(_, _, _, f, ..) if f.footnote.is_some() => seq.push((ti, usize::MAX, ' ', 0.0, 0)),
            Tok::One(c, _, sz, _, _, o) | Tok::Space(c, _, sz, _, _, o) => seq.push((ti, usize::MAX, *c, *sz, *o)),
            Tok::Word(cs, sz, ..) => {
                for (k, (c, _, o)) in cs.iter().enumerate() {
                    seq.push((ti, k, *c, *sz, *o));
                }
            }
        }
    }
    let wa = |c: char| matches!(c,
        '\u{3005}'..='\u{3007}' | '\u{3041}'..='\u{3096}' | '\u{309D}'..='\u{309F}'
        | '\u{30A1}'..='\u{30FA}' | '\u{30FC}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}'
        | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}'
        | '\u{FF10}'..='\u{FF19}' | '\u{FF21}'..='\u{FF3A}' | '\u{FF41}'..='\u{FF5A}'
        | '\u{FF66}'..='\u{FF9F}' | '\u{20000}'..='\u{3FFFF}');
    let latin = |c: char| c.is_ascii_alphabetic()
        || (('\u{C0}'..='\u{24F}').contains(&c) && c.is_alphabetic())
        || (odf && (('\u{370}'..='\u{52F}').contains(&c) && c.is_alphabetic()));
    let digit = |c: char| c.is_ascii_digit();
    let between = |a: char, b: char| {
        let pair = |x: &dyn Fn(char) -> bool| (wa(a) && x(b)) || (x(a) && wa(b));
        (de && pair(&latin)) || (dn && pair(&digit))
    };
    for w in seq.windows(2) {
        let ((ti, k, a, sz, o), (_, _, b, ..)) = (w[0], w[1]);
        if !between(a, b) {
            continue;
        }
        let gap = if odf { 0.2 } else { 0.25 } * sz * PT_TO_MM;
        match &mut out[ti] {
            Tok::One(_, x, ..) | Tok::Space(_, x, ..) => *x += gap,
            Tok::Word(cs, ..) => cs[k].1 += gap,
        }
        *kerns.entry(o).or_insert(0.0) += gap;
        if odf {
            *gaps.entry(o).or_insert(0.0) += gap;
        }
    }
}

/// **The space between two paragraphs** (mm). The space after the paragraph
/// above is already laid down, so this returns what is left to add of the
/// next paragraph's space before.
///
/// Word adds the two only when the settings hold
/// `w:doNotUseHTMLParagraphAutoSpacing` (ECMA-376 17.15.1.44). Without it
/// Word spaces paragraphs the way HTML does: the two overlap and the larger
/// one wins. `collapse` is true for the overlapping case.
///
/// Measured in Word's PDFs (docs/design/word-templates.ja.adoc, the section
/// on the space between paragraphs). The letter `65dc06b1`, which has no
/// such setting, asks 18pt after and 2pt before and Word leaves 18.0pt;
/// 18pt and 24pt leave 24.2pt; 48pt and 2pt leave 48.0pt; `b30688e1` asks
/// 18pt and 18pt and leaves 18.0pt. Adding would give 20, 42, 50 and 36pt.
/// The screenplay `16da075b` does hold the setting and there 8pt after and
/// 6pt before leave 14pt: its two styles alternate, and measuring both
/// directions the gaps differ by exactly the 6pt space before, which would
/// be 0 if the larger one won. Word lays the page out at 1/300 inch, so a
/// difference up to 0.24pt reads as a match
pub(super) fn space_between_mm(prev_after: f32, space_above: f32, collapse: bool) -> f32 {
    if collapse { (space_above - prev_after).max(0.0) } else { space_above }
}

/// **1行の高さ(mm)。** 本文 10.5pt に対する行送りです。
///
/// 画面も紙も PDF も**この1つを見ます**。アプリの側に置いていたので、
/// エンジンから PDF を作る道を足したとき 6.30mm と 6.40mm の2つになり、
/// 同じ文書が別の頁数に折れる形になっていました(2026-08-27)。
pub const LINE_MM: f32 = 6.4;

/// **取り消し線の位置**(字の大きさに対する割合。ベースラインから上が正)。
/// 画面と紙で同じ値を使います(2026-09-11 発注者「取り消し線が上すぎないか」。
/// 画面だけ 0.53 em の高さに引いていました)。
///
/// OOXML(ECMA-376 §17.3.2.37 `w:strike`)は「1本の横線を引く」としか言わず、
/// 位置は書体の OS/2 テーブル(yStrikeoutPosition)が持ちます。この機械の書体を
/// 読むと、Noto Serif CJK 0.31・Noto Sans CJK 0.33・梅 0.26・IPA 明朝 0.42・
/// Liberation Serif 0.21 em でした。その中ほどの 0.28 を使います
pub const STRIKE_EM: f32 = 0.28;
/// **The underline's centre for a face that gives no figures** (em, negative
/// below the baseline). The writers take the face's `post` table first
/// (`paper::pdfw::underline_em`, 2026-09-29)
pub const UNDERLINE_EM: f32 = -0.18;

/// **行の箱の中で、ベースラインが上端から何 mm 下か。**
///
/// 残りの `LINE_MM - BASE_UP_MM`(2.4mm)が字の足の分です。
///
/// 頁割りはここを見ます。見ないとベースラインだけで判断してしまい、
/// **最後の行の足が下の余白へ 1.4mm はみ出します**(2026-08-29 に測って
/// 分かりました。Word は行の箱ごと入る分しか置かないので、同じ文書が
/// 1ページあたり1行ずれていました)。
pub const BASE_UP_MM: f32 = 4.0;

/// **ヘッダーの位置**(用紙の上端から字の頭まで。mm)。docx の `w:header="851"`
/// (twip)と同じ 15.0mm。[`layout_hf`] が使う
pub const HEADER_MM: f32 = 15.0;
/// **フッターの位置**(用紙の下端から字の底まで。mm)。docx の `w:footer="992"` と
/// 同じ 17.5mm
pub const FOOTER_MM: f32 = 17.5;

pub struct Frame {
    pub measure_mm: f32,   // 行長
    pub line_height_mm: f32,
    pub y0_mm: f32,        // 最初のベースライン
}

/// 段落の列を行に組む。
///
/// 禁則はその場で解決する(後処理にしない — 後から字を送ると送った先が
/// 行長を超えるため)。行を折る瞬間に:
///   1. 折る原因の字が行頭禁則なら、新しい行の頭が禁則でなくなるまで
///      前の行の末尾から字を引き取る(追い出し)
///   2. 前の行の末尾に行末禁則(開き括弧)が残っていれば、それも引き取る
///
/// 引き取った分だけ前の行は短くなる — 行長を超える方向には決して動かない。
///
/// 段落を行長で折る。x はまだ置かない(呼ぶ側が揃え・字下げを決める)。
/// 1行目の字下げ(mm)。段落が持つ twips から。負(ぶら下げ)は 0 とみなす。
///
/// **組み手と呼ぶ側の両方が同じ値を使う**ので、ここに1つだけ置きます。
pub(super) fn first_line_mm(para: &Paragraph, base: f32) -> f32 {
    // **文字数での指定は、その段落の字の大きさで解きます**(2026-09-01)。
    // Word が書き置いた twip はその段落の大きさで解いた値なので、こちらの
    // 既定(10.5pt)で解くとずれます。調査票は 12pt の段落で 240twip です
    // 文字数の指定は、**その段落の字の大きさ**で解きます。基準は
    // 「run が言わないとき」の受けなので、run が言えばそちらです
    let pt = para.runs.first().and_then(|r| r.size_pt).unwrap_or(base);
    let tw = match para.first_line_chars {
        Some(c) => c / 100.0 * pt * 20.0,
        None => para.first_line_twips as f32,
    };
    // **負はぶら下げ**(docx の `w:hanging`)。1行目だけ左へ出て、行長は
    // その分だけ長くなります。前は 0 に潰していたので、内閣府の調査票の
    // 注記が全部の行で揃ってしまい、「(注)」が下の行と同じ位置に
    // 出ていました(2026-09-01 発注者)。
    //
    // 左のインデント([`left_mm`])より左へは出しません — 紙の余白から
    // はみ出すためです
    (tw / 20.0) * 25.4 / 72.0 + leading_pictures_mm(para) - list_hang_mm(para, pt * 25.4 / 72.0)
}

/// **段落の頭に置かれた画像の幅(mm)。**
///
/// docx の `<wp:inline>` は run の中に入るので、字と同じ行に並びます。
/// 前は段落の下にしか置けず、内閣府の document_4 では見出しの絵が
/// 見出しの1行下に落ちていました(2026-09-01)。1行目の字下げに足すと、
/// 折り返しも揃えもそのまま正しくなります — 中央揃えなら絵と字を
/// ひとまとまりにして中央に置きます。
///
/// **見るのは頭(位置0)に在る画像だけです。** 途中に入る絵は、行の中の
/// どこで折るかまで見ないと置けないので、今までどおり段落の下です。
pub(super) fn leading_pictures_height(para: &Paragraph) -> f32 {
    para.images
        .iter()
        .chain(para.images_new.iter())
        .filter(|im| im.off == 0)
        .map(room_of)
        .fold(0.0, f32::max)
}

/// The height an object asks for in its line: its own and the margins of an odt object
fn room_of(im: &InlineImage) -> f32 {
    let (t, b) = im.valign.margins_mm();
    im.h_mm + t + b
}

/// **The least height (mm) of an ODF line that holds nothing but an object**: the natural height
/// of the paragraph's mark when the document has the setting Writer gives to files that come from
/// Word (`IgnoreTabsAndBlanksForLineCalculation`), and none otherwise. MEASURED on LibreOffice
/// 26.8.3.1 (2026-12-26): a 0.3cm shape in a paragraph of 22pt Noto Serif CJK JP is a line of
/// 31.5pt with the setting (also at 80% spacing) and of 8.5pt without it
fn odf_object_floor(doc: &Document, natural_mm: f32) -> f32 {
    let on = doc.odf_compat.as_ref().is_some_and(|c| c.iter().any(|(n, _, v)| n == "IgnoreTabsAndBlanksForLineCalculation" && v == "true"));
    if on { natural_mm } else { 0.0 }
}

/// The line height (mm, with the factor of the paragraph) that a line of an object alone takes
/// its extra from when the spacing is over 100%: the one of the Western face. MEASURED on
/// LibreOffice 26.8.3.1 (2026-12-26): 10pt Liberation Serif with 22pt Noto Serif CJK JP beside it
/// adds 1.7pt at 115% and 5.8pt at 150%
fn odf_spacing_mm(para: &Paragraph, base: f32, line_mm: f32) -> f32 {
    let pt = para.runs.first().map_or(base, |r| r.pt(base));
    para.odf_empty_face
        .as_deref()
        .and_then(|f| crate::font::odf_line_pt(Some(f), pt, true))
        .map_or(line_mm, |l| l * PT_TO_MM * para.spacing())
}

/// Put an image, or a drawn shape, on the sheet at `rect` ([x, top, w, h])
fn put_picture(sheet: &mut Sheet, im: &InlineImage, rect: [f32; 4]) {
    match &im.shape {
        Some(xml) => {
            // (its pictures are drawn with its shapes, in the order of the file)
            sheet.inline_shapes.push((xml.clone(), rect, im.parts.clone()));
        }
        None => sheet.images.push((im.bytes.clone(), rect, im.fill)),
    }
}

/// Put a picture that stands in a line of a table cell on the sheet. A picture wider than the
/// cell is cut at the cell's right edge (`right`): Word shows 96.7mm of the 101.6mm balloon photo
/// of its balloon card, up to the edge of the cell (2026-10-16). The cut is a fill rectangle
/// reaching past the shown box (ECMA-376 20.1.8.30), which the paper side already draws and cuts
fn put_in_cell(sheet: &mut Sheet, im: &InlineImage, rect: [f32; 4], right: f32) {
    let [x, top, w, h] = rect;
    let shown = right - x;
    if x + w > right + 0.01 && shown > 0.01 && im.shape.is_none() {
        let mut cut = im.clone();
        // (a picture that is cut already keeps its own cut)
        let [l, t, r, b] = im.fill.unwrap_or_default();
        cut.fill = Some([l * w / shown, t, 1.0 - (1.0 - r) * w / shown, b]);
        put_picture(sheet, &cut, [x, top, shown, h]);
    } else {
        put_picture(sheet, im, rect);
    }
}

/// Whether a picture stands in the middle of the text: it has a place after
/// the first character of the paragraph (the head ones are laid by
/// [`leading_pictures_mm`], the floating ones by the paper side). Word draws an
/// inline picture (`wp:inline`, ECMA-376 20.4.2.8) at its place in the line,
/// as LibreOffice does a picture anchored as a character
pub(super) fn is_mid_image(para: &Paragraph, im: &InlineImage) -> bool {
    im.off != 0 && im.off != usize::MAX && para.runs.iter().any(|r| !r.text.is_empty())
}

/// The cell a picture follows: the last one whose byte offset is before the
/// picture's. A line break cell cannot carry the picture (its width is
/// dropped), so a picture right after a break has a cell of its own.
fn mid_image_cell(im: &InlineImage, lines: &[Vec<Cell>]) -> Option<(usize, usize)> {
    // A picture right after a line break has a cell of its own at the start of
    // the next line (see `break_para`): a break character that is not at the
    // end of its line and has the picture's byte offset
    for (li, line) in lines.iter().enumerate() {
        if let Some(ci) = line.iter().position(|c| c.ch == '\n' && c.off == im.off && c.w_mm > 0.0) {
            return Some((li, ci));
        }
    }
    let mut best = None;
    for (li, line) in lines.iter().enumerate() {
        for (ci, c) in line.iter().enumerate() {
            if c.off < im.off {
                best = Some((li, ci));
            }
        }
    }
    best.filter(|&(li, ci)| lines[li][ci].ch != '\n')
}

/// **The pictures that stand in the lines of a paragraph**, per line: the
/// index of the picture in `images` followed by `images_new`, and the index of
/// the cell it follows. The width of the picture is in that cell's width
/// (see [`tokenize`]), so the picture stands at the cell's right edge.
pub(super) fn mid_images_by_line(para: &Paragraph, lines: &[Vec<Cell>]) -> Vec<Vec<(usize, usize)>> {
    let mut out: Vec<Vec<(usize, usize)>> = vec![Vec::new(); lines.len()];
    for (k, im) in para.images.iter().chain(para.images_new.iter()).enumerate() {
        if !is_mid_image(para, im) {
            continue;
        }
        if let Some((li, ci)) = mid_image_cell(im, lines) {
            out[li].push((k, ci));
        }
    }
    out
}

/// Put the pictures of one line on the sheet, each at the right edge of the
/// cell it follows with its bottom on the baseline `y` (Word's rule for an
/// inline picture). Pictures after the same cell stand side by side.
/// How far the pictures of a line reach above and below the baseline, for a
/// line whose text goes `asc` above and `desc` below it (the pictures that sit
/// on the baseline reach their height up, none down)
pub(super) fn mid_extent(all: &[&InlineImage], mids: &[(usize, usize)], asc: f32, desc: f32) -> (f32, f32) {
    let mut up = 0.0f32;
    let mut down = 0.0f32;
    for &(k, _) in mids {
        let im = all[k];
        let top = im.valign.top_mm(im.h_mm, asc, desc);
        up = up.max(-top + im.valign.margins_mm().0);
        down = down.max(top + im.h_mm);
    }
    (up, down)
}

pub(super) fn put_mid_images(sheet: &mut Sheet, para: &Paragraph, cells: &[Cell], mids: &[(usize, usize)], y: f32, asc: f32, desc: f32) {
    let all: Vec<&InlineImage> = para.images.iter().chain(para.images_new.iter()).collect();
    let mut done = vec![false; mids.len()];
    for a in 0..mids.len() {
        if done[a] {
            continue;
        }
        let ci = mids[a].1;
        let group: Vec<usize> = (a..mids.len()).filter(|&b| mids[b].1 == ci).collect();
        let total: f32 = group.iter().map(|&b| all[mids[b].0].w_mm).sum();
        let Some(c) = cells.get(ci) else { continue };
        // The width is part of the cell; without it (a cell the layout
        // narrowed) the pictures follow the cell
        let end = c.x_mm + c.w_mm;
        let mut x = if c.w_mm >= total - 0.01 { end - total } else { end };
        for &b in &group {
            let im = all[mids[b].0];
            put_picture(sheet, im, [x, y + im.valign.top_mm(im.h_mm, asc, desc), im.w_mm, im.h_mm]);
            x += im.w_mm;
            done[b] = true;
        }
    }
}

pub(super) fn leading_pictures_mm(para: &Paragraph) -> f32 {
    para.images
        .iter()
        .chain(para.images_new.iter())
        .filter(|im| im.off == 0)
        .map(|im| im.w_mm)
        .sum()
}

/// 左のインデント(mm)。**twip の指定があればそちらが勝ちます。**
///
/// 段数(`indent`)は全角2文字きざみなので、1文字や3文字を表せません。
/// docx から読んだ細かい値は `left_twips` が持っているので、それを先に
/// 見ます(2026-08-30)。`em` は全角1文字の幅(mm)です。
/// How far past the end of a line a token may stand and still count as fitting (mm)
const FIT_EPS_MM: f32 = 0.003;

/// Whether `b` goes on in the box of `a` (ECMA-376 17.3.1.24 `w:pBdr`, 17.3.1.7 `w:between`):
/// both have the same left and right edge of the text (Euro-Office compares the smaller of
/// the left indent and the first line's, and the right indent) and the same top, left, bottom
/// and right borders, and `b` does not start a page or a column, nor does `a` end a section
/// (`Paragraph.private_CompareBorderSettings`, `Paragraph.Get_CompiledPr2`)
pub(super) fn boxed_together(a: &Paragraph, b: &Paragraph) -> bool {
    let edge = |p: &Paragraph| (p.left_twips + p.first_line_twips.min(0), p.indent, p.right_twips);
    edge(a) == edge(b)
        && a.border.same_box(&b.border)
        && !b.page_break_before
        && !b.column_break_before
        && a.sect.is_none()
}

pub(super) fn left_mm(para: &Paragraph, em: f32) -> f32 {
    // A negative left indent (`w:ind w:left="-945"`) pulls the text into
    // the margin; it used to count as no indent (2026-09-19, a MHLW form
    // whose text box sat 16.7mm too far right)
    if para.left_twips != 0 {
        return (para.left_twips as f32 / 20.0) * 25.4 / 72.0;
    }
    if docx_item(para) {
        return 0.0;
    }
    para.indent as f32 * em * 2.0 + list_hang_mm(para, em)
}

/// An item of a list of a docx, at the level the file gives it: its indents are those of the level,
/// also when they are 0
fn docx_item(para: &Paragraph) -> bool {
    para.list_id.is_some() && para.list_level.is_some_and(|l| l.indent_at_read == para.indent)
}

/// **箇条書き・段落番号の項目のぶら下げ**(mm)。印は左のインデントの位置に
/// 置き、本文はその 2 字右から始めて、折り返した行も本文の位置に揃えます。
/// Word の日本語の既定(`w:ind w:left="420" w:hanging="420"` = 2 字)と同じです
/// (2026-09-11 発注者「項目には字下げが必要」)。
///
/// 段落が自分で `w:ind` を持っていれば(docx の numbering.xml から来た値も
/// 含む)そちらに従い、ここは 0 です。
pub(super) fn list_hang_mm(para: &Paragraph, em: f32) -> f32 {
    let own_w = para.left_twips != 0 || para.first_line_twips != 0 || para.first_line_chars.is_some();
    if para.list != ListKind::None && !own_w && !docx_item(para) { em * 2.0 } else { 0.0 }
}

/// The characters and the face of a list mark. The code of a symbol face (an odt keeps U+F0B7 with
/// `Symbol`) is shown as the character it looks like, in the face of the text: a face that is not
/// there drew an empty box
pub(crate) fn mark_look<'a>(para: &Paragraph, mk: &'a str) -> (std::borrow::Cow<'a, str>, Option<String>) {
    let of_text = || para.runs.first().and_then(|r| r.font.clone());
    match &para.list_font {
        Some(f) => {
            let shown = crate::symbol_marks(mk, f);
            if shown == mk { (mk.into(), Some(f.clone())) } else { (shown.into(), of_text()) }
        }
        None => (mk.into(), of_text()),
    }
}

/// The characters of a list mark with their size, look and face, not yet placed
fn mark_cells(para: &Paragraph, m: &Metrics, mk: &str, base: f32) -> Vec<Cell> {
    let (mk, own) = mark_look(para, mk);
    // (whether the level's own face draws the mark, not that of the text)
    let own = own.filter(|f| para.list_font.as_ref() == Some(f));
    let mut asian = false;
    mk.chars()
        .map(|ch| {
            // An odt's mark takes the face of each character's script, a weak one that of the
            // character before it and at the start the Western one (MEASURED on LibreOffice
            // 26.8.3.1, 2026-12-26)
            asian = crate::font::odf_script(ch).unwrap_or(asian);
            let look = match &para.odf_label {
                Some(l) => Some(&l[usize::from(asian)]),
                None => para.runs.first(),
            };
            // The level's own size for the mark, else the text's
            let size = para.list_size_pt.or(look.and_then(|r| r.size_pt)).unwrap_or(base);
            let mut fmt = look.map(|r| r.fmt.clone()).unwrap_or_default();
            // **The mark takes the colour the level gives it** (`w:lvl/w:rPr`,
            // ECMA-376 17.9.6 and 17.3.2.6), which is not the colour of the text
            // behind it. Word's booklet template paints its bullets `63A537` and
            // the text black (2026-09-21)
            if let Some(c) = &para.list_color {
                fmt.color = Some(c.clone());
            }
            fmt.bold |= para.list_bold;
            let font = own.clone().or_else(|| look.and_then(|r| r.font.clone()));
            // (The mark is not part of the text, so `off` stays at the head of the paragraph)
            Cell { ch, x_mm: 0.0, w_mm: m.advance_for(font.as_deref(), ch, size), size_pt: size, fmt, font, off: 0, kern_mm: 0.0 }
        })
        .collect()
}

/// **The cells a list mark puts in front of the text.**
///
/// The mark itself, and the tab that carries the text on to the left indent
/// when the level leaves `w:suff` out (ECMA-376 17.9.28). The caret steps
/// over all of them, so the count has to match what [`break_para`] builds.
pub(super) fn marker_cells(para: &Paragraph, m: &Metrics, marker: Option<&str>, base: f32) -> usize {
    let Some(mk) = marker else { return 0 };
    let base = base * para_scale(para);
    let mk = mark_cells(para, m, mk, base);
    let w: f32 = mk.iter().map(|c| c.w_mm).sum();
    let hang = (-first_line_mm(para, base)).max(if para.list_gap_pt > 0.0 { w + para.list_gap_pt * PT_TO_MM } else { 0.0 });
    let before = w * para.list_jc;
    let w = w - before;
    // The tab after the mark: to the hanging indent, or to the next tab stop when the mark is wider
    mk.len() + usize::from(before > 0.0) + usize::from(tab_after_mark(para, hang) && (w < hang || para.list_gap_pt <= 0.0))
}

/// The numbers of the lists while a document is laid out
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CellCounts {
    /// The lists of a docx, which the document defines ([`Document::list_defs`])
    docx: crate::ListCounts,
    /// The items in the cells of tables of the other lists that have a number of their own
    cells: std::collections::BTreeMap<u32, usize>,
}

/// The definition of the list of a docx that a paragraph is an item of
fn list_def<'a>(doc: &'a Document, para: &Paragraph) -> Option<(u32, &'a crate::ListDef)> {
    let id = para.list_id?;
    doc.list_defs.get(&id).map(|d| (id, d))
}

/// Whether the empty paragraph `bi` needs no room at the foot of its page. The paragraph that only
/// ends a section, and so its page, stands at the foot of a full page (Word 16.0: the templates
/// whose table fills the page before a section break). Nor does an empty paragraph between a table
/// and the end of its section, or the one that has to follow a table at the end of a docx, make a
/// page: a table a hair higher than Word's would be followed by a blank one
fn closes_page(doc: &Document, bi: usize) -> bool {
    let ends = |i: usize| matches!(&doc.blocks[i], Block::Para(p) if p.sect.as_ref().is_some_and(|s| !s.continuous));
    let empty = |i: usize| matches!(&doc.blocks[i], Block::Para(p) if !paragraph_prints(p) && p.anchors.is_empty());
    let after_table = |i: usize| i > 0 && matches!(doc.blocks[i - 1], Block::Table(_));
    if ends(bi) {
        // LibreOffice gives it its room like any other, and a page that has nothing else (MEASURED
        // on 26.8.3.1, 2026-12-26). The line of 1pt is not in the file: the reader puts it after
        // a table to end the section
        return !doc.odf_source || matches!(&doc.blocks[bi], Block::Para(p) if p.line_pt == Some((1.0, true)));
    }
    if doc.odf_source || !after_table(bi) {
        return false;
    }
    bi + 1 == doc.blocks.len() || (empty(bi) && empty(bi + 1) && ends(bi + 1))
}

/// The mark of an item of a list of a docx. A bullet starts the numbers of the deeper levels again,
/// so it is counted too, and shows the mark the paragraph has
fn docx_mark(counts: &mut CellCounts, para: &Paragraph, id: u32, def: &crate::ListDef) -> Option<String> {
    let mark = counts.docx.next(id, def, para.level());
    if para.list == ListKind::Bullet {
        return para.marker(0);
    }
    mark
}

/// Whether a tab stands between the mark and the text (`w:suff`, ECMA-376 17.9.28). `hang` is the
/// hanging indent in mm. A list of a docx without one has the tab too
fn tab_after_mark(para: &Paragraph, hang: f32) -> bool {
    !para.list_no_tab && (hang > 0.0 || docx_item(para))
}

/// 欧文の語の分割点(Knuth-Liang のパターン。TeX と同じ方式)。
/// 前半の字数を返す。avail(残りの幅)に「前半 + '-'」が収まる最長の点を選ぶ。
pub(super) fn hyphen_split(cs: &[(char, f32, usize)], size_pt: f32, m: &Metrics, font: Option<&str>, avail: f32) -> Option<usize> {
    use hyphenation::{Hyphenator, Load};
    static DICT: std::sync::OnceLock<Option<hyphenation::Standard>> = std::sync::OnceLock::new();
    let dict = DICT
        .get_or_init(|| {
            hyphenation::Standard::from_embedded(hyphenation::Language::EnglishUS).ok()
        })
        .as_ref()?;
    let word: String = cs.iter().map(|(c, _, _)| *c).collect();
    // 数字入りの語(型番など)は折らない
    if word.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let hyphen_w = m.advance_for(font, '-', size_pt);
    let mut best = None;
    for b in dict.hyphenate(&word).breaks {
        // 語は ASCII なのでバイト位置 = 字数
        let w: f32 = cs[..b].iter().map(|(_, w, _)| *w).sum();
        if w + hyphen_w <= avail {
            best = Some(b);
        }
    }
    best
}

/// セルの中の左右の余白(mm)。docx の `w:tblCellMar` の既定は 108twip
/// (1.9mm)で、こちらは少し狭く取っています
pub(super) const CELL_PAD: f32 = 1.4;

/// **セルの中の上下の余白(mm)。** docx の `w:tblCellMar` の既定は
/// **上下とも 0** です。
///
/// 前は左右と同じ 1.4mm を上下にも入れていました。字はセルの上から置き、
/// 罫線はセルの下の端に引くので、足した余白が全部「字の下」に溜まります。
/// 内閣府の面談の記録では、罫線が自分の字から 12.6pt 離れて次の行の字に
/// 乗っていました(元は 2.5pt。2026-09-01 発注者)。
pub(super) const CELL_PAD_V: f32 = 0.0;

/// **見出しの見え方**(2026-08-15)。基準の字に対する倍率で持つ。
///
/// 前は `ParaStyle::Heading` を**組版が一度も見ていなかった** — docx の
/// `pStyle` も styles.xml も読めていて、模型にも `Heading(n)` として
/// 入っているのに、本文と同じ大きさで組まれていた。生成した納品書も
/// 既存の見本(報告書.docx)も見出しが平らで、実機で見て気づいた。
///
/// **模型には触らない。** 見出しであること(何であるか)は模型の持ち物で、
/// 大きく太く組むこと(どう見えるか)は組版の持ち物。読み書きは前のまま
/// なので、開いて保存しても文書は変わらない。
///
/// 倍率は自前で書き出す styles.xml と揃う値にした(基準 10.5pt のとき
/// H1≒15.8pt・H2≒14.2pt・H3≒12.6pt。styles.xml は 16/14/12pt)。
/// **絶対の pt にしないのは**、基準の字が大きい文書で見出しが本文より
/// 小さくなるのを避けるため。
///
/// **まだ読んでいない物**: 文書自身の styles.xml。そこに書かれた本当の
/// 大きさ・色・前後の空きは読めていないので、ここは既定の見え方でしかない。
/// 見出しの前後の空きも入れていない(段の送りに関わるので別便)
/// 見出しの行の高さの倍率。**docx へ書く行の高さもこれを見ます**
/// (書かないと開いた側が自分の既定を当て、頁数が食い違います)
pub fn head_scale_of(style: ParaStyle) -> f32 {
    head_scale(style)
}

/// The heading scale of a paragraph. A paragraph that names a docx style
/// (`style_id`) is sized by that style's chain and gets no scale: Word's
/// memo template has "To:" in a Heading 1 whose chain says 9pt, and the
/// 1.5 of the AsciiDoc heading made it 13.5pt (2026-09-19). Nor does a heading of an odt, which
/// is of the style "Heading N" of the file without naming it (and one that the file does not
/// define has the size and the weight of the template)
pub(super) fn para_scale(para: &Paragraph) -> f32 {
    if para.style_id.is_some() || crate::font::odf_lines() { 1.0 } else { head_scale(para.style) }
}

pub(super) fn head_scale(style: ParaStyle) -> f32 {
    match style {
        // 文書の表題。見出し1 より大きい(テンプレートが言えばそちらが勝つ)
        ParaStyle::Title => 1.8,
        ParaStyle::Heading(1) => 1.5,
        ParaStyle::Heading(2) => 1.35,
        ParaStyle::Heading(3) => 1.2,
        // 4 以降も見出しではあるので、本文よりは大きくする
        ParaStyle::Heading(_) => 1.1,
        _ => 1.0,
    }
}

/// **段落の前の空き**(mm)。文書が言っていればそれ、言っていなくて見出しなら
/// 既定の空き。docx の `w:spacing w:before` は pt で持っている。
///
/// 見出しの既定を置くのは、**見出しが本文に貼り付いて見えるのを防ぐ**ため
/// (Word の Heading も styles.xml に前の空きを持っている — うちはまだ
/// styles.xml を読まないので、ここで既定として与える)。
/// 文書が明示していればそちらが勝つ。
pub(super) fn space_before_mm(para: &Paragraph, base: f32) -> f32 {
    if para.space_before_pt > 0.0 {
        return para.space_before_pt * 25.4 / 72.0;
    }
    // A document (or its style) that says 0 has decided; the heading
    // default below is for documents that say nothing (2026-09-19,
    // Word's resume: Heading 2 sits on Normal's before=0, and every row
    // of its table started 9.8pt too low)
    if para.before_explicit || para.style_id.is_some() {
        return 0.0;
    }
    match para.style {
        ParaStyle::Heading(1) => base * 0.9 * 25.4 / 72.0,
        ParaStyle::Heading(_) => base * 0.7 * 25.4 / 72.0,
        _ => 0.0,
    }
}

/// 段落の後の空き(mm)。[`space_before_mm`] と同じ決め方で、見出しの既定は
/// 前より小さい — **見出しは次の本文と組で読む**ものなので、上を広く、
/// 下を狭くすると塊が見える(組版の定石)
pub(super) fn space_after_mm(para: &Paragraph, base: f32) -> f32 {
    if para.space_after_pt > 0.0 {
        return para.space_after_pt * 25.4 / 72.0;
    }
    if para.after_explicit || para.style_id.is_some() {
        return 0.0;
    }
    match para.style {
        ParaStyle::Heading(_) => base * 0.25 * 25.4 / 72.0,
        _ => 0.0,
    }
}

/// The marks of content controls at the run ([`crate::doc::OdfControl`])
fn control_marks(r: &Run) -> impl Iterator<Item = &(Option<String>, f32)> {
    r.fmt.odf_control.iter().flat_map(|k| k.start.iter().chain(k.end.iter()))
}

/// The size and the face of the characters of a line whose ascent is the largest. `para` is the
/// line as [`line_alone`] cuts it out. Blanks count only
/// where they count for the height of the line ([`crate::font::blank_without_height`]) or where
/// there is nothing else
fn tallest_face(para: &Paragraph, cells: &[Cell], own: &Option<String>) -> Option<(f32, Option<String>)> {
    let blank = |c: &Cell| crate::font::blank_without_height(c.ch);
    let only_blanks = cells.iter().all(blank);
    cells
        .iter()
        .filter(|c| c.size_pt > 0.0 && !c.ch.is_control() && (only_blanks || !blank(c)))
        .map(|c| (c.font.clone(), c.size_pt))
        .chain(para.runs.iter().flat_map(control_marks).cloned())
        .filter_map(|(f, pt)| {
            let f = f.or_else(|| own.clone());
            let up = crate::font::line_ascent_em(f.as_deref())? * pt;
            Some((up, pt, f))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, size, f)| (size, f))
}

/// **1行の高さ(mm)。**
///
/// 決め方は Word と LibreOffice に合わせて2段です。まず書体と字の大きさから
/// 高さを出し、その上に段落の指定を掛けます
/// (LibreOffice は `sw/source/core/text/itrform2.cxx` の `CalcRealHeight`)。
///
/// - `w:lineRule="exact"` — その高さで固定します
/// - `w:lineRule="atLeast"` — その高さを下限にします
/// - `w:lineRule="auto"` — 書体から出した高さに倍率を掛けます
///
/// 書体の名前が分からない段落(AsciiDoc から起こした文書など)は、
/// [`Frame::line_height_mm`] をそのまま使います。
/// **行の箱の中で字を置く高さ。** 返りは `y_mm`(箱の上から [`BASE_UP_MM`])
/// からの下がり(mm)。
///
/// 決めは OOXML の仕様(ECMA-376 第1部 §17.3.1.33 `spacing`)にある:
/// `lineRule` が `atLeast` / `exact` のとき、字は**その行の高さの底に置く**
/// (高さが足りなければ上から切れる)。Word は余りを上 80% / 下 20% に配る。
/// 実測(2026-09-08、開催通知・議事録の Word の PDF)では、ベースラインは箱の
/// 底から 0.28 × 字の大きさ上 — 11pt(箱 18.15pt)で箱の上から 15.1pt、
/// 16pt(箱 27.2pt)で 22.5pt。倍率(`auto`)の余りは Word は**下**に置く
/// (字は箱の上)ので、箱でなく字の自然な高さで置く。
/// `w:noExtraLineSpacing`(互換の設定。余りを全部下に置く)はまだ見ない
pub(super) fn dip_of(para: &Paragraph, frame: &Frame, base: f32, font: Option<&str>, size_pt: f32, pitch: f32) -> f32 {
    let odf_grid = on_odf_grid(para, pitch);
    let _plain = odf_grid.then(crate::font::plain_line_rules);
    let lh = lh_of(para, frame, base, font, pitch);
    let natural_h = face_line_height_mm(para, base, font).unwrap_or(frame.line_height_mm * para_scale(para));
    let box_h = match para.line_pt {
        Some(_) => lh,
        None => natural_h.min(lh),
    };
    // **`w:lineRule="exact"` の行は、箱の 4/5 の所に腰が来ます。**
    //
    // ECMA-376 17.3.1.33 は行の高さを固定するとだけ書いていて、その中の
    // どこに字を置くかは書いていません。Word の PDF で測ると、腰は箱の
    // 上から高さの 0.8 倍の所です。Word の入場券の型紙の `Title`
    // (`w:line="500" w:lineRule="exact"` = 25pt、字は 28pt)は
    // 20.04pt、`Subtitle`(`w:line="400"` = 20pt、字は 23pt)は 16.04pt
    // で、どちらも高さ × 0.8 と 0.04pt しか違いません。字の大きさにも
    // 書体にもよりません(2026-09-20)
    let mut baseline = match para.line_pt {
        Some((_, true)) => box_h * 0.8,
        // LibreOffice puts the baseline of a line under 100% there too (MEASURED on 26.8.3.1:
        // 0.80 of the line at 80% and 90% in Noto Sans CJK JP and BIZ UDPMincho)
        None if para.spacing() < 1.0 && crate::font::odf_lines() => lh * 0.8,
        // **A multiple (`w:lineRule="auto"`) leaves its extra below the
        // text, and squeezes the text when it is under 1.** The line is the
        // font's own height times the factor. The baseline sits at the
        // font's ascent, and only a factor under 1 scales that ascent down,
        // so a line taller than the text keeps the text at the top.
        //
        // Measured in Word's PDFs of the business plan e22e6b47
        // (2026-09-22). Its `TOC Heading` is 36pt Univers at 1.1: the line
        // is 49.07pt and the text's baseline sits 13.41pt above the line's
        // bottom, which is the font's own descent (9pt) plus the 4.46pt the
        // factor added. Its `TOC2` is 10.08pt at 0.9 and its cover `Title`
        // 65pt at 0.8; both put the baseline at the ascent times the factor.
        // The cover letter e93a3c0c at 1.0 puts it at the plain ascent
        None => match crate::font::line_ascent_em(font) {
            Some(em) => size_pt * em * para.spacing().min(1.0) * PT_TO_MM,
            None => box_h - size_pt * 0.28 * PT_TO_MM,
        },
        _ => box_h - size_pt * 0.28 * PT_TO_MM,
    };
    // **行グリッド**(2026-09-09)。倍率の段落は、グリッドに切り上げた1行の中に
    // 字を**まん中**に置く(LibreOffice の Word 互換の組み方と同じ。Word の PDF で
    // 測って直す予定)
    if odf_grid {
        // On the grid of an odt the letters stand in the middle of the line, also when its height
        // is given
        let line = if para.line_pt.is_some() { lh } else { odf_grid_start(natural_h, pitch) };
        // (of a line with smaller letters than the others of the paragraph, their own height)
        let natural_h = crate::font::line_em(font).map_or(natural_h, |em| size_pt * em * PT_TO_MM);
        let up = crate::font::line_ascent_em(font).map_or(natural_h - size_pt * 0.28 * PT_TO_MM, |em| size_pt * em * PT_TO_MM);
        baseline = up + (line - natural_h) / 2.0;
    } else if pitch > 0.0 && para.snaps_to_grid() && para.line_pt.is_none() {
        baseline += (grid_up(natural_h, pitch) - natural_h) / 2.0;
    }
    // **The mark is where the baseline is, not a floor for it.** `y_mm` is
    // the box top plus [`BASE_UP_MM`], a fixed 4mm, and the writers draw at
    // `y_mm + dip_mm`; clamping at 0 pinned every line whose baseline sits
    // less than 4mm below its box top — that is, anything under about 12pt
    // — to 11.34pt. The header of Word's business plan template 8989d4b5
    // is 7.92pt and Word draws it 7.5pt below the header distance, where we
    // drew it 11.3pt below (2026-09-21)
    baseline - BASE_UP_MM
}

/// **行グリッドに合わせた高さ**(mm)。Word は行の高さをグリッドの行送り
/// (`w:docGrid w:linePitch`)の整数倍に**切り上げる**。10.5pt の MS 明朝
/// (自然な高さ 12.2pt ほど)は 18pt に、18pt を超える書体(游明朝の 10.5pt は
/// 18.4pt)は 36pt になる — 「游明朝だと行間が広がる」の正体です
pub fn grid_up(mm: f32, pitch_pt: f32) -> f32 {
    if pitch_pt <= 0.0 {
        return mm;
    }
    let p = pitch_pt * PT_TO_MM;
    ((mm - GRID_SLACK_PT * PT_TO_MM) / p).ceil().max(1.0) * p
}

/// **The line of a paragraph that holds a drawing and nothing else** (picture, inline shape,
/// SmartArt): its height in mm and the distance from the line's top to the top of the drawing.
/// `h` is the height of the tallest drawing and `natural_h` the natural height of a text line of the
/// paragraph's face (the paragraph mark counts). `None` leaves the line as the caller had it.
///
/// Measured in Word 16.0 build 20625 (Windows, 2026-12-11, `tools/word_grid_samples.py`), docx
/// files of one drawing alone in a paragraph, MS Mincho 10.5pt, which is 13.62pt a line:
///
/// * On a grid (`w:docGrid` `lines` or `linesAndChars`, `w:snapToGrid` on) the line is the
///   natural height `max(h, text line)` rounded up to a multiple of `w:linePitch`, and the
///   drawing is centred in it. With 18pt pitch: 10pt, 14pt, 17pt and 18pt give 18pt, 19pt
///   gives 36pt, 50pt gives 54pt, 100pt and 101pt give 108pt, 240pt gives 252pt; the drawing
///   stands (line - h) / 2 below the top. With 14.6pt pitch: 14pt gives 14.6pt, 17pt 29.2pt,
///   100pt 102.2pt, 240pt 248.2pt. Pictures and inline shapes give the same numbers.
/// * A multiple (`w:lineRule="auto"`) takes the larger of pitch x factor and the rounded
///   height (1.5 at 18pt: 14pt gives 27pt, 50pt and 100pt give 54pt and 108pt; 0.8 gives 18pt,
///   54pt, 108pt), the drawing still centred.
/// * `atLeast` of 20pt: the rounded height, or 20pt when that is more, with the extra above the
///   drawing (14pt picture: line 20pt, drawing 4pt below the top). `atLeast` of 0 and
///   `w:snapToGrid` off do not touch the grid: the line is `max(h, text line)`.
/// * `exact` of 20pt: the line is 20pt whatever the drawing is (50pt and 100pt are not larger),
///   and the drawing's bottom is 0.8 of the line below its top (16pt), with or without a grid.
/// * Without a grid the line is `max(h, text line)` and a drawing lower than the text line
///   stands at its bottom (a 10pt picture is 3.62pt below the top of a 13.62pt line). A
///   multiple adds (factor - 1) text lines: 1.5 gives 20.8pt for a 14pt picture with the
///   drawing at the top, 0.8 gives 11.3pt with the drawing at the bottom.
///
/// ECMA-376 17.6.5 (docGrid), 17.3.1.32 (snapToGrid) and 17.3.1.33 (spacing) fix the pitch, the
/// snapping and the three line rules but not where the drawing stands in the line.
pub(super) fn picture_line(para: &Paragraph, h: f32, natural_h: f32, pitch_pt: f32) -> Option<(f32, f32)> {
    let n = h.max(natural_h);
    let snap = pitch_pt > 0.0 && para.snaps_to_grid();
    match para.line_pt {
        Some((pt, true)) => {
            let l = pt * PT_TO_MM;
            Some((l, 0.8 * l - h))
        }
        Some((pt, false)) if pt <= 0.0 => Some((n, n - h)),
        Some((pt, false)) => {
            let v = pt * PT_TO_MM;
            if snap {
                let g = grid_up(n, pitch_pt);
                let l = v.max(g);
                Some((l, (l - g) + (g - h) / 2.0))
            } else {
                let l = v.max(n);
                Some((l, l - h))
            }
        }
        None if snap => {
            let g = grid_up(n, pitch_pt);
            let l = if para.spacing() != 1.0 { (pitch_pt * PT_TO_MM * para.spacing()).max(g) } else { g };
            Some((l, (l - h) / 2.0))
        }
        None if (para.spacing() - 1.0).abs() < 1e-3 => Some((n, n - h)),
        // Without a grid a multiple adds (factor - 1) of a text line: below the drawing when
        // it is over 1, and taking from the top (the drawing stands at the bottom) when it is
        // under 1 (14pt: 20.8pt at 1.5 and 11.3pt at 0.8; 50pt: 56.8pt and 47.3pt)
        None => {
            let l = n + (para.spacing() - 1.0) * natural_h;
            Some((l, if para.spacing() < 1.0 { l - h } else { 0.0 }))
        }
    }
}

/// The height of a line that holds a drawing standing on the text's baseline, with text beside
/// it, on a grid, and the distance the line's content stands below the line's top:
/// `natural` is the height without the grid (the drawing's part above the baseline plus what
/// the text has below it). Word 16.0 build 20625 (2026-12-11): the line is `natural` rounded up
/// to the pitch (a multiple of the pitch times the factor for `w:lineRule="auto"`) and the
/// content is centred in it. A 14pt picture beside 10.5pt MS Mincho (natural 17.1pt) gives 18pt
/// with the picture 0.48pt below the top at 18pt pitch, 29.2pt and 6.1pt at 14.6pt; 50pt gives
/// 54pt and 58.4pt; 100pt gives 108pt and 116.8pt.
pub(super) fn picture_text_line(para: &Paragraph, natural: f32, pitch_pt: f32) -> (f32, f32) {
    let g = grid_up(natural, pitch_pt);
    let l = if para.spacing() != 1.0 { (pitch_pt * PT_TO_MM * para.spacing()).max(g) } else { g };
    (l, (l - natural) / 2.0)
}

/// **空の段落しか無い頁は作らない**(2026-09-20)。
///
/// `<w:br w:type="page"/>` の後に空の段落が並び、そこで節が切れる形では、
/// Word は頁を 1 回しか割りません。JST の計画書(`keikaku1_*`)がこの形で、
/// うちはヘッダーだけの空の頁を 1 枚多く作っていました。Word の PDF では
/// 「8．研究開発計画」の頁の見出しが y=91.96pt にあり、ほかの節の頭の頁と
/// 同じ位置です。空の段落は前の頁の末尾に残り、新しい頁には出ていません。
///
/// そこで、節の区切りで頁を割るとき、直前の改ページとの間に字も絵も無ければ、
/// **直前の改ページの方を取り消します**。節の区切りが持っている紙の指定を
/// 生かすためです。直前が別の節の区切りなら触りません(紙の指定が対になって
/// いるため)。
fn drop_break_over_empty(sheet: &mut Sheet, y: f32) {
    let Some(&last) = sheet.breaks.last() else { return };
    if last >= y - 0.01 {
        return;
    }
    // A break that a section made carries the paper for the next section
    if sheet.sect_pages.iter().any(|(at, _)| (at - last).abs() < 0.01) {
        return;
    }
    let mut present = false;
    for l in sheet.lines.iter().filter(|l| l.y_mm >= last - 0.01 && l.y_mm < y - 0.01) {
        present = true;
        if l.cells.iter().any(|c| !c.ch.is_whitespace()) {
            return;
        }
    }
    if !present {
        return;
    }
    let on_the_way = |ys: f32, h: f32| ys + h > last - 0.01 && ys < y - 0.01;
    if sheet.images.iter().any(|(_, b, _)| on_the_way(b[1], b[3]))
        || sheet.inline_shapes.iter().any(|(_, b, _)| on_the_way(b[1], b[3]))
        || sheet.float_images.iter().any(|f| on_the_way(f.rect[1], f.rect[3]))
        || sheet.rules.iter().any(|r| on_the_way(r.at[1].min(r.at[3]), (r.at[3] - r.at[1]).abs()))
    {
        return;
    }
    sheet.breaks.pop();
}

/// Whether the lines of the paragraph stand on the line grid of the page of an odt
fn on_odf_grid(para: &Paragraph, pitch: f32) -> bool {
    pitch > 0.0 && para.snaps_to_grid() && crate::font::odf_lines()
}

/// **The height of a line on the line grid of an odt** (mm). MEASURED on the PDFs of LibreOffice
/// 26.8.3.1 with pitches of 18pt and 15.6pt, faces of 1.0 and 1.448 em, 8 to 20pt (2026-12-26):
///
/// * The height of the face (without the addition of `MsWordCompGridMetrics`) is rounded up to
///   the grid. An empty paragraph takes one step (`empty` below).
/// * Spacing over 100% multiplies the rounded height (10.5pt at 150%: 27pt on 18pt, 14pt in the
///   1.448 em face 54pt); under 100% changes nothing.
/// * An exact height stays as it is. With a minimum the line is as high as the larger of the
///   minimum and the rounded height.
///
/// The letters stand in the middle of the rounded height ([`dip_of`])
fn odf_grid_line(para: &Paragraph, frame: &Frame, base: f32, font: Option<&str>, pitch: f32) -> f32 {
    let _plain = crate::font::plain_line_rules();
    let natural = face_line_height_mm(para, base, font).unwrap_or(frame.line_height_mm * para_scale(para));
    let empty = odf_unformatted(para) && para.odf_empty_span.is_none() && para.spacing() >= 1.0;
    match para.line_pt {
        // (a minimum of 0 leaves the height of the face, as Word does)
        Some((0.0, false)) => natural,
        Some((pt, true)) => pt * PT_TO_MM,
        Some((pt, false)) => (pt * PT_TO_MM).max(odf_grid_start(natural, pitch)),
        None => {
            let up = if empty { pitch * PT_TO_MM } else { odf_grid_start(natural, pitch).max(pitch * PT_TO_MM) };
            up * para.spacing().max(1.0)
        }
    }
}

/// Whether the paragraph of an odt has no text and a spacing over 100%. What the spacing adds goes by
/// the Western face at the size of the paragraph ([`odf_spacing_mm`]), not by the height of the
/// line. MEASURED on LibreOffice 26.8.3.1 (2026-12-26) at 108%, 115%, 150% and 200%, on a line grid
/// and off it: 12pt in MS Gothic over Liberation Serif is 17.4pt high at 100% and 24.3pt at 150%
fn odf_empty_over(para: &Paragraph) -> bool {
    crate::font::odf_lines()
        && para.spacing() > 1.0
        && para.line_pt.is_none()
        && para.images.is_empty()
        && para.list == ListKind::None
        && para.runs.iter().all(|r| r.text.is_empty() && r.fmt.field.is_none() && r.fmt.footnote.is_none())
}

/// **How much lower the last line of a paragraph of an odt is than its others** when the spacing
/// is over 100% (mm). LibreOffice keeps the part over 100% as space below the paragraph and
/// measures it on the face alone. MEASURED on 26.8.3.1 (2026-12-26):
///
/// * On the line grid: 10.5pt in the 1.448 em face at 150% on 18pt, 27pt between the lines and
///   25.6pt to the next paragraph (18 + 0.5 x 15.2).
/// * Under the last paragraph of a cell: the line height of the Western face, 6.0pt at 150% and
///   12.05pt at 200% for 10.5pt (Liberation Serif, 1.149 em), whatever the face of the text is
fn odf_last_line_less(para: &Paragraph, frame: &Frame, base: f32, font: Option<&str>, pitch: f32, cell_end: bool) -> f32 {
    const WESTERN_EM: f32 = 1.149;
    let over = para.spacing() - 1.0;
    let grid = on_odf_grid(para, pitch);
    if over <= 0.0 || odf_empty_over(para) || para.line_pt.is_some() || !crate::font::odf_lines() || !(grid || cell_end) {
        return 0.0;
    }
    let line = lh_of(para, frame, base, font, pitch) / para.spacing();
    // (a line in a Western face is as high as that already)
    if cell_end && !grid && !para.runs.iter().any(|r| r.font.as_deref().or(font).is_some_and(crate::font::has_kanji)) {
        return 0.0;
    }
    let below = if cell_end {
        base * WESTERN_EM * PT_TO_MM
    } else {
        let _plain = crate::font::plain_line_rules();
        face_line_height_mm(para, base, font).unwrap_or(frame.line_height_mm * para_scale(para))
    };
    (line - below) * over
}

/// `y` rounded up to the lines of the grid. In squared mode an odt starts a paragraph
/// and a table there, `y` being the distance below the top of the text
fn odf_grid_start(y: f32, pitch: f32) -> f32 {
    let step = pitch * PT_TO_MM;
    (y / step - 0.01).ceil().max(0.0) * step
}

/// **How far a line may sit over the grid pitch and still count as one grid
/// line** (pt). 0.1pt is two of Word's twips.
///
/// Measured in Yokohama's `0581_20210225` (2026-09-20). Two empty 14pt
/// paragraphs have baselines 113.52pt and 131.52pt in Word's PDF, exactly
/// 18.00pt apart, so Word keeps the line inside one 18pt grid line. Rounding
/// straight up gave it two, and the document came out two pages instead of
/// one.
///
/// **This is a tolerance, and it stands in for a rule we have not found.**
/// It was re-examined on 2026-09-21; DESIGN.adoc has the numbers. Word's own
/// PDFs put ＭＳ 明朝's line advance at 1.297 em, not the 1.292 em of the
/// table in `engine/src/font.rs` (13.6224pt over 26 lines and 13.6145pt over
/// 12 lines, both at 10.5pt, in documents with no line grid and no
/// `w:spacing w:line`). At 14pt that is 18.16pt, which is 0.16pt over the
/// grid and past this allowance, so the measured advance and this constant do
/// not agree. Word still keeps that line in one grid line, while it gives the
/// same document's 16pt title two, so Word is not counting
/// `ceil(advance / pitch)` at all.
///
/// The face's own metrics cannot settle it either. ＭＳ 明朝 and
/// ＭＳ Ｐゴシック are not on this machine, and Word writes the same
/// descriptor for both into its PDFs (`/Ascent` 859, `/Descent` -141, exactly
/// 1.000 em), over a subset rebuilt at 256 units per em with a rewritten
/// hhea.
///
/// **Word does give 14pt two grid lines in another document.** The 14pt
/// ＭＳ Ｐゴシック of 中小機構's `shoryokuka.smrj.go.jp__property_label_ippan`
/// is 36.00pt apart on the same 18pt pitch. Those runs are bold, and Word's
/// PDF draws them 50/51 short in y while drawing the same file's non-bold
/// text square, so Word is using some other face for them.
const GRID_SLACK_PT: f32 = 0.1;

/// **The height of a line that holds only a picture, in an odt** (mm), for a picture `pic_mm`
/// high, a line of `line_mm` (the natural line height of the paragraph's face times the
/// proportional line spacing `factor`). Measured in LibreOffice 25.2.3.2's PDFs (2026-11-11), a
/// 3cm picture alone in a paragraph:
///
/// * Under 100% the line is the picture's height times the factor (1.0cm: 28.35pt at 100%,
///   22.65pt at 80%, 14.15pt at 50%).
/// * Over 100% the line is the picture plus `(factor - 1)` times the natural line height of
///   the paragraph's face at its size: Liberation Serif 12pt (13.79pt natural) at 150% adds
///   6.9pt, 28pt (32.2pt) at 200% adds 32.2pt, 10pt at 108% adds 0.9pt; Noto Sans CJK JP
///   (1.448 em) 12pt adds 1.35pt, 8.7pt and 17.4pt at 108%, 150% and 200%.
pub(super) fn odf_picture_line_mm(pic_mm: f32, line_mm: f32, factor: f32) -> f32 {
    if factor < 1.0 {
        pic_mm * factor
    } else if factor > 1.0 {
        pic_mm + line_mm * (1.0 - 1.0 / factor)
    } else {
        pic_mm
    }
}

/// How far above the top of its line a picture alone in an odt paragraph begins (mm) when the
/// spacing is under 100%: the picture stands on the baseline, which is at 80% of the line
/// ([`odf_picture_line_mm`]). MEASURED on LibreOffice 26.8.3.1 (2026-12-26): a picture of 212.7pt
/// at 90% begins 59.6pt above its line
fn odf_picture_shift_mm(pic_mm: f32, factor: f32) -> f32 {
    if factor < 1.0 { pic_mm * (1.0 - 0.8 * factor) } else { 0.0 }
}

/// `pitch` は行グリッドの行送り(pt。0 で無し)。`exact` の段落は
/// グリッドを見ません(その高さで固定)。`atLeast` は下限を当てた後に切り上げます。
/// ただし **`atLeast` で値が 0 の段落は合わせません**(2026-09-09、Word の PDF で
/// 3枚確かめた: 12pt の字が 18pt の升でなく自然な 15.6pt で送られていた。
/// 値が 240 の atLeast は升に合っていた)
pub(super) fn lh_of(para: &Paragraph, frame: &Frame, base: f32, font: Option<&str>, pitch: f32) -> f32 {
    if odf_empty_over(para) {
        let one = Paragraph { line_spacing: 1.0, ..para.clone() };
        let line = lh_of(&one, frame, base, font, pitch);
        return line + odf_spacing_mm(&one, base * para_scale(para), line) * (para.spacing() - 1.0);
    }
    if on_odf_grid(para, pitch) {
        return odf_grid_line(para, frame, base, font, pitch);
    }
    let natural_h = match face_line_height_mm(para, base, font) {
        Some(mm) => mm,
        None => frame.line_height_mm * para_scale(para),
    };
    let snap = pitch > 0.0 && para.snaps_to_grid();
    let basic = if snap { grid_up(natural_h, pitch) } else { natural_h };
    match para.line_pt {
        // exact は書体を見ません。atLeast は下限です
        Some((pt, true)) => pt * PT_TO_MM,
        Some((pt, false)) if pt <= 0.0 => natural_h,
        // **最小値(`atLeast`)の段落は行グリッドに合わせません**(2026-09-09、
        // Word の PDF で測った)。前は指定を満たした後さらにグリッドへ切り上げて
        // いたので、19.3pt のグリッドの表のセルで「最小 20.6pt」の空の段落が
        // 38.6pt になり、横浜市の道路廃止通知は行が倍の高さだった(Word の行は
        // 28pt = 20.6pt + 余白)
        Some((pt, false)) => natural_h.max(pt * PT_TO_MM),
        // **倍率(1.5 行など)は升の倍率です**(2026-09-09、Word の PDF で測った)。
        // 字が升に収まる段落は 升 × 倍率(14.55pt の升で 1.5 行は 21.8pt)。字が升より
        // 高い段落は、切り上げた高さの方が大きければそちら(12pt の字が 14.55pt の
        // 升で 1.5 行なら 2 升 = 29.1pt。前は 2 升 × 1.5 = 43.7pt で、厚労省の届が
        // 1 頁に収まらなかった)
        None => {
            if snap && para.spacing() != 1.0 {
                (pitch * PT_TO_MM * para.spacing()).max(basic)
            } else {
                basic * para.spacing() + odf_blank_spacing_mm(para, base, font, natural_h)
            }
        }
    }
}

/// What a spacing of more than 100% adds to a line of an odt (mm). **LibreOffice puts it above the
/// line**, and that of the last line below the paragraph, which shows where the lines of a
/// paragraph are not equally high: between a line of 11.6pt and one of 18.4pt under it at 150%
/// stand 9.2pt more, and 5.8pt the other way round (MEASURED on 26.8.3.1, 2026-12-26)
fn odf_extra_mm(doc: &Document, para: &Paragraph, frame: &Frame, base: f32, font: Option<&str>, pitch: f32) -> f32 {
    if !doc.odf_source || para.spacing() <= 1.0 || para.line_pt.is_some() || on_odf_grid(para, pitch) {
        return 0.0;
    }
    let one = Paragraph { line_spacing: 1.0, ..para.clone() };
    lh_of(para, frame, base, font, pitch) - lh_of(&one, frame, base, font, pitch)
}

/// What the blanks between the words of an odt line add to a spacing of more than 100%. They do not
/// count for the height of the line, but the part over 100% goes by the tallest text with them.
/// Blanks at the end and tabs add nothing. MEASURED on LibreOffice 26.8.3.1 (2026-12-26) with a
/// blank of 18.4pt between words of 11.6pt: 0 at 80% and 100%, 1.0pt at 115%, 3.4pt at 150%
fn odf_blank_spacing_mm(para: &Paragraph, base: f32, font: Option<&str>, line_mm: f32) -> f32 {
    let over = para.spacing() - 1.0;
    let blank = |r: &Run| !r.text.is_empty() && r.text.chars().all(crate::font::blank_without_height);
    if over <= 0.0 || !para.runs.iter().any(blank) {
        return 0.0;
    }
    let end = para.runs.iter().rposition(|r| !r.text.is_empty() && !blank(r)).unwrap_or(0);
    let base = base * para_scale(para);
    let tall = para.runs[..end]
        .iter()
        .filter(|r| blank(r) && !r.text.contains('\t'))
        .filter_map(|r| crate::font::odf_line_pt(r.font.as_deref().or(font), r.pt(base), false))
        .fold(0.0f32, f32::max);
    (tall * PT_TO_MM - line_mm).max(0.0) * over
}

/// `para` with the narrower advance of its bold Yu Mincho runs in a column
/// ([`crate::font::vertical_bold_shrink_em`]), or `None` when no run is one
fn vertical_bold(para: &Paragraph, pfont: Option<&str>, base: f32) -> Option<Paragraph> {
    let hit = |r: &Run| {
        r.fmt.bold && crate::font::vertical_line_em_of_run(r.font.as_deref().or(pfont), pfont).is_some()
    };
    if !para.runs.iter().any(hit) {
        return None;
    }
    let mut q = para.clone();
    let scale = para_scale(&q);
    for r in &mut q.runs {
        if hit(r) {
            r.fmt.spacing_pt -= crate::font::vertical_bold_shrink_em() * r.pt(base * scale);
        }
    }
    Some(q)
}

/// The paragraph with the text of one of its lines only, for the height of that line. `None` when
/// the line is as high as the paragraph.
///
/// * The empty line after a break at the end has the height of the paragraph mark, or of the last
///   text where the file tells no mark, measured as an empty paragraph is.
/// * A line of an odt is as high as the tallest face in it, not in the paragraph (LibreOffice). The
///   break that ends a line adds nothing to it.
fn line_alone(doc: &Document, para: &Paragraph, cells: &[Cell], line_no: usize) -> Option<Paragraph> {
    if cells.is_empty() {
        let r = para.mark.as_deref().or(para.runs.last()).filter(|_| line_no > 0)?;
        let r = Run { text: String::new(), ..r.clone() };
        return Some(Paragraph { runs: vec![r], odf_empty_face: None, odf_empty_span: None, ..para.clone() });
    }
    let one = |a: &Run, b: &Run| a.size_pt == b.size_pt && a.font == b.font;
    let marks = para.runs.iter().any(|r| r.fmt.odf_control.is_some());
    if !doc.odf_source || !marks && para.runs.windows(2).all(|w| one(&w[0], &w[1])) {
        return None;
    }
    let from = cells.iter().map(|c| c.off).min()?;
    let to = cells.iter().map(|c| c.off + c.ch.len_utf8()).max()?;
    let mut at = 0;
    let mut runs = Vec::new();
    for r in &para.runs {
        let (a, b) = (at, at + r.text.len());
        at = b;
        if r.text.is_empty() {
            if a >= from && a <= to {
                runs.push(r.clone());
            }
        } else if let Some(t) = r.text.get(from.clamp(a, b) - a..to.clamp(a, b) - a).filter(|t| !t.is_empty()) {
            let mut r = Run { text: t.to_string(), ..r.clone() };
            if let Some(k) = r.fmt.odf_control.as_mut().filter(|_| from > a || to < b) {
                let k = std::sync::Arc::make_mut(k);
                k.start = k.start.take().filter(|_| from <= a);
                k.end = k.end.take().filter(|_| to >= b);
            }
            runs.push(r);
        }
    }
    if runs.iter().any(|r| !matches!(r.text.as_str(), "" | "\n")) {
        runs.retain(|r| r.text != "\n");
    }
    (!runs.is_empty()).then(|| Paragraph { runs, ..para.clone() })
}

/// The height of a line of the body, which is the width of its column in a vertical document.
/// A single line of a face measured in vertical Word documents
/// ([`crate::font::vertical_line_em`]) has its own height there; everything else keeps the
/// height of a horizontal line.
fn lh_body(doc: &Document, para: &Paragraph, frame: &Frame, base: f32, font: Option<&str>, pitch: f32) -> f32 {
    // A column on the line grid keeps the pitch of the grid
    let on_grid = pitch > 0.0 && para.snaps_to_grid();
    if doc.vertical && para.line_pt.is_none() && !on_grid && !para.runs.is_empty() {
        let scale = para_scale(para);
        let mut tall: Option<f32> = None;
        for r in &para.runs {
            match crate::font::vertical_line_em_of_run(r.font.as_deref().or(font), font) {
                Some(em) => {
                    let mm = r.pt(base * scale) * em * PT_TO_MM;
                    tall = Some(tall.map_or(mm, |t: f32| t.max(mm)));
                }
                None => return lh_of(para, frame, base, font, pitch),
            }
        }
        if let Some(mm) = tall {
            return mm * para.spacing();
        }
    }
    lh_of(para, frame, base, font, pitch)
}

/// **書体と字の大きさから出した1行の高さ(mm)。**
///
/// その行に乗る一番大きい字が決めます。書体を1つも名乗っていない段落は
/// `None` を返します。行送りの倍率は [`crate::font::line_em`] が引きます。
fn face_line_height_mm(para: &Paragraph, base: f32, font: Option<&str>) -> Option<f32> {
    let base = base * para_scale(para);
    // A paragraph with no letters has the height of its mark. With letters the base size is not a
    // least height: it only stands for a run that states no size (a 10pt paragraph in a document
    // of 11pt has lines of 10pt)
    let blank = |r: &Run| crate::font::no_line_height(&r.text) && r.fmt.field.is_none() && r.fmt.footnote.is_none();
    let empty = para.runs.iter().all(blank);
    // (LibreOffice has a rounding of its own for the lines of an odt)
    let height = |name: Option<&str>, pt: f32| {
        crate::font::odf_line_pt(name, pt, empty).or_else(|| crate::font::line_em(name).map(|em| pt * em)).map(|pt| pt * PT_TO_MM)
    };
    if let Some((face, pt)) = para.odf_empty_span.as_ref().filter(|_| odf_unformatted(para)) {
        if let Some(mm) = height(face.as_deref().or(font), *pt) {
            return Some(mm);
        }
    }
    let western = para.odf_empty_face.as_deref().filter(|_| odf_unformatted(para));
    if let Some(mm) = western.and_then(|f| height(Some(f), para.runs.first().map_or(base, |r| r.pt(base)))) {
        return Some(mm);
    }
    let mut tallest = if para.runs.is_empty() { height(font, base) } else { None };
    for r in para.runs.iter().filter(|r| empty || !blank(r)) {
        // (The border round the text stands above and below it in an odt, [`border_room`])
        let border = if crate::font::odf_lines() { r.fmt.border().map_or(0.0, |b| 2.0 * (b.w_pt + b.pad_pt) * PT_TO_MM) } else { 0.0 };
        let mm = height(r.font.as_deref().or(font), r.pt(base))? + border;
        tallest = Some(tallest.map_or(mm, |t: f32| t.max(mm)));
    }
    for (face, pt) in para.runs.iter().flat_map(control_marks) {
        tallest = height(face.as_deref().or(font), *pt).map(|mm| tallest.map_or(mm, |t| t.max(mm))).or(tallest);
    }
    tallest
}

/// Whether LibreOffice lays the paragraph out without formatting it: it has no text, is aligned
/// left with a spacing of 100% or more or holds an empty span ([`Paragraph::odf_empty_span`]), and
/// has neither a line height of its own, a number, a bookmark nor a drawing. Its height is the Western face's then, one step on
/// a line grid; every other empty paragraph is as high as its mark. MEASURED on 26.8.3.1
/// (2026-12-26) with 10pt in Noto Serif CJK JP over Liberation Serif: 11.5pt aligned left, 14.4pt
/// justified
fn odf_unformatted(para: &Paragraph) -> bool {
    crate::font::odf_lines()
        && para.runs.iter().all(|r| r.text.is_empty() && r.fmt.field.is_none() && r.fmt.footnote.is_none())
        && (para.align == Align::Left && para.spacing() >= 1.0 || para.odf_empty_span.is_some())
        && para.line_pt.is_none()
        && para.anchors.is_empty()
        && para.images.is_empty()
        && (para.bookmarks.is_empty() || para.odf_empty_span.is_some())
        && para.list == ListKind::None
}

/// An empty paragraph whose height changes when a drawing lies over it ([`crate::wrap::Covers`]);
/// one with an empty span has the height of the span either way
fn odf_bare(para: &Paragraph) -> bool {
    para.odf_empty_span.is_none() && odf_unformatted(para)
}

/// Tells [`crate::wrap::Covers`] where the pages of the sheet begin so far
fn cover_pages(sheet: &mut Sheet, frame: &Frame, pg: Option<PageSetup>) {
    let pg = pg.unwrap_or_default();
    let tops = std::iter::once(frame.y0_mm).chain(sheet.breaks.iter().copied()).map(|b| b - BASE_UP_MM).collect();
    sheet.covers.set_pages(tops, pg.h_mm - pg.top_mm - pg.bottom_mm);
}

/// The empty paragraph as LibreOffice formats it: as high as its mark. (An empty paragraph that is
/// not aligned left always is, and the alignment of no letters shows nowhere)
fn odf_formatted(para: &Paragraph) -> Paragraph {
    Paragraph { align: Align::Justify, ..para.clone() }
}

/// 節ごとの用紙を、**ブロックの番号で引ける形**に開く。
///
/// docx は `w:sectPr` を**その節の終わりに**置く。つまりある段落に効いている
/// 用紙は「**その段落以降で最初に現れる節末**のもの」で、どれにも当たらない
/// 後ろの部分だけが `Document::page`(最後の節)になる。
/// **後ろから前へ**なぞると、これがそのまま書ける — 前から数えると
/// 必ず1つずれる(節末の段落自身がどちらの節かを取り違える)。
///
/// 節が1つも無ければ空を返す。呼ぶ側はそのとき今までどおりに振る舞う。
/// ブロック `bi` が属する節のヘッダー・フッター。節を終える段落(`sect` を持つ物)
/// を `bi` から先に探し、その番号で [`Document::sect_hf`] を引く。無ければ
/// `None`(最後の節 = 文書の `header` / `footer`)
pub fn section_hf_at(doc: &Document, bi: usize) -> Option<crate::doc::SectionHf> {
    for (j, b) in doc.blocks.iter().enumerate().skip(bi) {
        if let Block::Para(p) = b {
            if p.sect.is_some() {
                return doc.sect_hf_of(j).cloned();
            }
        }
    }
    None
}

/// The key in [`Document::sect_hf`] of the section that block `bi` belongs to, when it has one
pub fn section_hf_key_at(doc: &Document, bi: usize) -> Option<usize> {
    for (j, b) in doc.blocks.iter().enumerate().skip(bi) {
        if let Block::Para(p) = b {
            if p.sect.is_some() {
                return doc.sect_key(j);
            }
        }
    }
    None
}

pub fn section_geometry(doc: &Document) -> Vec<PageSetup> {
    if !doc.blocks.iter().any(|b| matches!(b, Block::Para(p) if p.sect.is_some())) {
        return Vec::new();
    }
    let mut cur = doc.page.unwrap_or_default();
    let mut geo = vec![cur; doc.blocks.len()];
    for (i, b) in doc.blocks.iter().enumerate().rev() {
        // 節末の段落は**その節に属する**ので、先に切り替えてから置く
        if let Block::Para(p) = b {
            if let Some(sb) = &p.sect {
                cur = sb.page;
            }
        }
        geo[i] = cur;
    }
    geo
}

pub fn layout(doc: &Document, m: &Metrics, frame: &Frame) -> Sheet {
    layout_memo(doc, m, frame, None).0
}

/// [`layout`] that puts in again the lines of the blocks `reuse` names (see
/// [`crate::layout_memo`]), and returns what it needs to do so for the next layout. The sheet is
/// the one `layout` makes
pub fn layout_memo(doc: &Document, m: &Metrics, frame: &Frame, reuse: Option<crate::layout_memo::Reuse>) -> (Sheet, crate::layout_memo::LayoutMemo) {
    let mut seen = crate::wrap::Hints::default();
    let on = crate::layout_memo::reusable_document(doc);
    let mut run = crate::layout_memo::MemoRun { reuse: reuse.filter(|_| on), out: Vec::new(), replayed: 0 };
    let sheet = layout_pass(doc, m, frame, &crate::wrap::Hints::default(), &mut seen, on.then_some(&mut run));
    seen.covers = sheet.covers.clone();
    if !seen.reach_up && !seen.dynamic && !seen.covers.late {
        return (sheet, crate::layout_memo::LayoutMemo { recs: run.out, replayed: run.replayed, scripts: Vec::new() });
    }
    // A floating drawing reaches up over lines of the paragraphs above its anchor, which are
    // already set: set the document again with the drawings' places known (Word wraps the lines
    // above the anchor paragraph too, and the drawing stays where it was)
    let mut next = crate::wrap::Hints::default();
    seen.covers = seen.covers.next_run();
    let mut sheet = layout_pass(doc, m, frame, &seen, &mut next, None);
    // A drawing aligned on the height of its paragraph (ODF) stands where the height of the
    // run before puts it, which changes the height a little: set the document once more
    if seen.dynamic {
        seen.para_h = next.para_h;
        sheet = layout_pass(doc, m, frame, &seen, &mut crate::wrap::Hints::default(), None);
    }
    (sheet, crate::layout_memo::LayoutMemo::default())
}

/// 紙面の下に出す脚注を組む。
///
/// 本文を組んだ**あと**に、置かれた印([`CharFormat::footnote`] を持つ字)を
/// なぞって拾う — 印は本文と同じ行に居るので、その行の y がそのまま
/// 「どのページの下に出すか」の手がかりになる。
///
/// 番号は本文の印と同じ数(出てくる順)。脚注の中の文字は本文より小さく組む。
pub(super) fn layout_notes(doc: &Document, m: &Metrics, frame: &Frame, sheet: &mut Sheet) {
    if doc.footnotes.is_empty() {
        return;
    }
    let base = doc.base_pt();
    // 印のある行を、出てくる順に拾う。番号の字は1桁ずつ別の Cell になるので、
    // **同じ印が続くぶんは1つに畳む**(2桁の脚注を2つと数えない)。
    // 畳むときも id だけで見ない — 下と同じ理由で、脚注と文末脚注は
    // 同じ id を持ちうる
    let mut anchors: Vec<(FootnoteRef, f32)> = Vec::new();
    for line in &sheet.lines {
        let mut last: Option<FootnoteRef> = None;
        for c in &line.cells {
            match &c.fmt.footnote {
                Some(fr) => {
                    if last.as_ref() != Some(fr) {
                        anchors.push((fr.clone(), line.y_mm));
                        last = Some(fr.clone());
                    }
                }
                None => last = None,
            }
        }
    }
    // 脚注の行の高さ。本文より小さく組む(Word の作法に近い比)
    let note_lh = frame.line_height_mm * 0.82;
    // 番号は本文の印と**同じ数え方**でなければ意味がない。だから
    // ここでも脚注と文末脚注を別々に、同じ順で数え直す
    let mut count = NoteCount::of(doc);
    // 文末脚注は紙の下ではなく**文書の末尾**へ。本文の行として後ろに足すので、
    // 普通に頁をまたいで流れる(Word もそこに集める)
    let mut tail: Vec<NoteBlock> = Vec::new();

    for (fr, at_y) in anchors.iter() {
        // **id だけで引いてはいけない。** docx は footnotes.xml と
        // endnotes.xml を別々に番号付けするので、どちらも 1・2・3… から
        // 始まり **id は必ず衝突する**。脚注か文末脚注かまで見て一意になる
        let Some((no, note)) = doc.footnotes.iter().enumerate()
            .find(|(_, n)| n.id == fr.id && n.endnote == fr.endnote)
        else {
            // 印はあるのに中身が引けない。**作り話をせず、出さない**
            continue;
        };
        let label = count.next(fr.endnote);
        // The width of the section (or of its columns) that holds the mark; an endnote stands at
        // the end of the document, in the last section
        let measure = if doc.vertical || sheet.num_sects.len() < 2 {
            frame.measure_mm
        } else {
            let at = if fr.endnote { f32::MAX } else { *at_y };
            sheet.num_sects.iter().rfind(|s| s.at <= at + 0.01).map_or(frame.measure_mm, |s| s.page.column_measure_mm())
        };
        let mut lines: Vec<Line> = Vec::new();
        let mut y = 0.0f32;
        let mut para_at = 0usize;
        for (pi, para) in note.paragraphs.iter().enumerate() {
            // 番号は注の頭に置く。箇条書きの印と同じ扱いで**本文の字ではない**
            let marker = (pi == 0).then(|| format!("{label} "));
            let marker_len = marker.as_ref().map_or(0, |k| k.chars().count());
            let mut throwaway = NoteCount::default();
            for (li, cells) in break_para(para, m, measure, marker.as_deref(),
                                    doc.hyphenate, &mut throwaway, base, doc.compress_punct, 0.0,
                                    doc.wrap_trail_spaces, &doc.kinsoku_rules).into_iter().enumerate() {
                let mut x = 0.0f32;
                let cells: Vec<Cell> = cells.into_iter()
                    .map(|mut c| { c.x_mm = x; x += c.w_mm; c })
                    .collect();
                y += note_lh;
                // (the number at the head of the note is not a letter of its text)
                let head = if li == 0 { marker_len.min(cells.len()) } else { 0 };
                let byte0 = para_at + cells[head..].iter().map(|c| c.off).min().unwrap_or(if li > 0 { para.text_len() } else { 0 });
                lines.push(Line { cells: cells.into(), y_mm: y, from_body: false, x0_mm: 0.0, byte0, cell: None,
                                  para0: usize::MAX, keep_next: false, keep_lines: false, widow: false, dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head });
            }
            para_at += para.text_len() + 1;
        }
        if lines.is_empty() {
            continue;
        }
        let block = NoteBlock { no, at_y: *at_y, lines, h_mm: y, col: None, x_mm: 0.0, w_mm: measure };
        if fr.endnote {
            tail.push(block);
        } else {
            sheet.notes.push(block);
        }
    }

    // 文末脚注を本文の後ろへ流す。**紙の下(sheet.notes)には入れない** —
    // 入れると印のあるページの下に出てしまい、置き場が違う
    if !tail.is_empty() {
        let mut y = sheet.lines.iter().map(|l| l.y_mm).fold(frame.y0_mm, f32::max);
        // 本文との間を1行あける(仕切りは引かない — 文末は改まった場所なので)
        y += frame.line_height_mm;
        for b in tail {
            sheet.end_notes.push((b.no, sheet.lines.len()..sheet.lines.len() + b.lines.len()));
            for l in b.lines {
                sheet.lines.push(Line { y_mm: y + l.y_mm, ..l });
            }
            y += b.h_mm;
        }
    }
}

/// ヘッダー(footer=false)・フッター(footer=true)を**1ページぶん**組む。
///
/// [`PAGE_MARK`] はそのページの番号、[`PAGES_MARK`] は総頁の字に置き換わる。
/// **表示専用** — 置き換えでバイト位置が変わるので、行の byte0 は編集と結ばない
/// (ヘッダーの編集は紙面上ではなくパネルで行う)。
/// y はページ上端からの mm、x は左余白からの mm(本文の行と同じ物差し)。
// **引数を束ねません。** どれも別々の物で、まとめた構造体を作ると
// 「何を渡したか」が呼ぶ側から見えなくなります(組版の位置は間違えても
// 静かにずれるだけなので、渡す物が目に見えている方が安全です)
#[allow(clippy::too_many_arguments)]
pub fn layout_hf(
    hf: &HeadFoot,
    m: &Metrics,
    pg: &PageSetup,
    line_height_mm: f32,
    page_no: usize,
    total: usize,
    footer: bool,
    base_pt: f32,
) -> Vec<Line> {
    layout_hf_with(hf, m, pg, line_height_mm, page_no, total, footer, base_pt, None)
}

/// **The same, with the document's styles.**
///
/// A header or footer part that holds a table is laid out as a little
/// document of its own, and that document had no styles at all. The
/// `Organization` style of Word's invoice template 0644da1f says
/// `w:sz w:val="36"`, and `[Company]` in its footer came out at the
/// document's 10pt where Word draws 18pt (2026-09-21).
#[allow(clippy::too_many_arguments)]
pub fn layout_hf_with(
    hf: &HeadFoot,
    m: &Metrics,
    pg: &PageSetup,
    line_height_mm: f32,
    page_no: usize,
    total: usize,
    footer: bool,
    base_pt: f32,
    old_one: Option<&Document>,
) -> Vec<Line> {
    let _rules = old_one.map(crate::font::line_rules);
    if !hf.blocks.is_empty() {
        return layout_hf_blocks(hf, m, pg, page_no, total, footer, base_pt, old_one);
    }
    if hf.paragraphs.is_empty() {
        return Vec::new();
    }
    let num = pg.page_fmt.label(page_no);
    let tot = total.to_string();
    let default_rules = KinsokuRules::default();
    let kinsoku_rules_here = old_one.map(|d| &d.kinsoku_rules).unwrap_or(&default_rules);
    let measure = pg.measure_mm();
    // **ヘッダーは用紙の上端から [`HEADER_MM`]、フッターは下端から [`FOOTER_MM`]**
    // (docx の `w:pgMar` の `w:header="851"` / `w:footer="992"` — こちらが書く値で、
    // Word はヘッダーの字の頭をその距離に、フッターの字の底をその距離に置く。
    // 2026-09-08、Word の PDF と並べて測った: 上から 42.5pt + 字の高さ、
    // 下から 17.5mm − 字の足)。前は上余白の 45% と下余白の頭に置いていた。
    // 余白が狭い紙では本文域に食い込まないよう、余白の 9 割で止める
    // (余白 20mm で 17.5mm が入るように。3/4 だと 15mm に縮んで 7pt ずれた)
    // 距離は用紙が言う(`w:pgMar` の `w:header` / `w:footer`。2026-09-09)。
    // 本文がヘッダーに食い込まないよう、本文の頭は [`crate::hf_push_mm`] が
    // 押し下げるので、ここでは余白で止めない
    let size_mm = base_pt * PT_TO_MM;
    // フッターは**最後の行の底**が距離の所に来る。行が増えたぶんは上へ積む
    // (Word と同じ。2 行のフッターの 1 行目は距離より 1 行上。2026-09-09)。
    // 先に 0 から組んで、行数が分かってからずらす
    let mut y = if footer { 0.0 } else { pg.header_mm + size_mm * 0.88 };
    let mut out = Vec::new();
    // Where each paragraph starts in the text of the part (the paragraphs joined by newlines),
    // which the editor of the header counts in
    let mut para_at = 0usize;
    for para in &hf.paragraphs {
        let start = para_at;
        para_at += para.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
        let mut para = para.clone();
        put_page_numbers(&mut para.runs, &num, &tot, crate::font::odf_lines());
        latin_default(&mut para, old_one.and_then(|d| d.font_latin.as_deref()));
        for cells in break_para(&para, m, measure, None, false, &mut NoteCount::default(),
                                base_pt, false, 0.0, false, kinsoku_rules_here) {
            let w: f32 = cells.iter().map(|c| c.w_mm).sum();
            let slack = (measure - w).max(0.0);
            let begin = match para.align {
                Align::Left | Align::Justify | Align::Distribute => 0.0,
                Align::Center => slack / 2.0,
                Align::Right => slack,
            };
            let mut x = begin;
            let gap = if para.align == Align::Distribute && cells.len() >= 2 {
                slack / (cells.len() - 1) as f32
            } else {
                0.0
            };
            let cells: Vec<Cell> = cells
                .into_iter()
                .map(|mut c| {
                    c.x_mm = x;
                    x += c.w_mm + gap;
                    c
                })
                .collect();
            let byte0 = start + cells.iter().map(|c| c.off).min().unwrap_or(0);
            out.push(Line { cells: cells.into(), y_mm: y, from_body: false, x0_mm: begin, byte0, cell: None,
                            para0: usize::MAX, keep_next: false, keep_lines: false, widow: false, dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head: 0 });
            y += line_height_mm;
        }
    }
    if footer {
        // Measured against the drawn baseline (`y_mm + dip_mm`), the same
        // as the block path
        let last = out.last().map(|l| l.y_mm + l.dip_mm).unwrap_or(0.0);
        let bottom_y = pg.h_mm - pg.footer_mm - size_mm * 0.28;
        for l in &mut out {
            l.y_mm += bottom_y - last;
        }
    }
    out
}

/// **表を持つヘッダー・フッターを組む**(2026-09-20)。
///
/// Word のテンプレートは、日付・題・頁番号を 1 行の表に入れたヘッダーを
/// よく使います。段落を平らに並べる道では欄の位置を持てないので、本文と
/// 同じ [`layout`] に通します。返る行は段落の道と同じ約束で、`y_mm` は
/// 用紙の上端からの mm、`Cell::x_mm` は本文の左端からの mm です。
#[allow(clippy::too_many_arguments)]
fn layout_hf_blocks(
    hf: &HeadFoot,
    m: &Metrics,
    pg: &PageSetup,
    page_no: usize,
    total: usize,
    footer: bool,
    base_pt: f32,
    old_one: Option<&Document>,
) -> Vec<Line> {
    let (mut lines, _) = hf_lines_and_cells(hf, m, pg, page_no, total, footer, base_pt, old_one);
    lines.iter_mut().for_each(|l| l.cell = None);
    lines
}

/// The lines of a header or footer, each with the cell it stands in, and the boxes of the cells, in
/// the coordinates of [`layout_hf_sheet`]: what a caret in the part is placed by
#[allow(clippy::too_many_arguments)]
pub fn hf_lines_and_cells(
    hf: &HeadFoot,
    m: &Metrics,
    pg: &PageSetup,
    page_no: usize,
    total: usize,
    footer: bool,
    base_pt: f32,
    old_one: Option<&Document>,
) -> (Vec<Line>, Vec<crate::doc::CellBox>) {
    if hf.blocks.is_empty() {
        return (layout_hf_with(hf, m, pg, LINE_MM, page_no, total, footer, base_pt, old_one), Vec::new());
    }
    let (mut sheet, offset) = hf_blocks_sheet(hf, m, pg, page_no, total, footer, base_pt, old_one);
    for l in &mut sheet.lines {
        l.from_body = false;
        l.y_mm += offset;
    }
    for b in &mut sheet.cell_boxes {
        b.top_mm += offset;
    }
    (sheet.lines, sheet.cell_boxes)
}

/// **A header or footer laid out from its blocks, with all it draws**: the
/// fills and rules of its table cells, its pictures and drawn shapes, as
/// well as its lines, in page coordinates (x from the left margin, y from
/// the top of the paper). [`layout_hf_with`] gives the lines only, and the
/// rest was lost: the black band of the footer table of Word's business
/// report and the red page number box in its header table (2026-10-16).
/// `None` for a part without blocks
#[allow(clippy::too_many_arguments)]
pub fn layout_hf_sheet(
    hf: &HeadFoot,
    m: &Metrics,
    pg: &PageSetup,
    page_no: usize,
    total: usize,
    footer: bool,
    base_pt: f32,
    old_one: Option<&Document>,
) -> Option<Sheet> {
    if hf.blocks.is_empty() {
        return None;
    }
    let (sheet, offset) = hf_blocks_sheet(hf, m, pg, page_no, total, footer, base_pt, old_one);
    let mut out = Sheet::default();
    copy_onto(sheet, 0.0, offset, &mut out);
    Some(out)
}

/// Cuts the runs of a paragraph of an odt into pieces of one script each and marks those that are
/// East Asian ([`crate::font::odf_pieces`]): the styles give the two scripts a face, a size and a
/// weight of their own. For the copy that is laid out
pub(crate) fn cut_odf_runs(p: &mut Paragraph) {
    let pieces = crate::font::odf_pieces(&p.runs.iter().map(|r| (r.text.as_str(), r.fmt.hint_ea)).collect::<Vec<_>>());
    let mut cut: Vec<Run> = Vec::with_capacity(p.runs.len());
    for (mut r, pieces) in std::mem::take(&mut p.runs).into_iter().zip(pieces) {
        match pieces.len() {
            0 => cut.push(r),
            1 => {
                r.fmt.explicit.asian = pieces[0].1;
                cut.push(r);
            }
            _ => {
                for (t, asian) in pieces {
                    let mut q = r.clone();
                    q.text = t;
                    q.fmt.explicit.asian = asian;
                    cut.push(q);
                }
            }
        }
    }
    p.runs = cut;
}

/// **Text typed into a run takes the face the file gives its kind of character.** A run of a docx
/// names a face for Latin text and one for East Asian text (`w:rFonts`, ECMA-376 17.3.2.26); the
/// reader cuts it into pieces, and a run of the model holds one face. A Latin letter typed into a
/// Japanese piece was shown in the document's own Latin face until the file was opened again
/// (2026-12-26). For the copy that is laid out, before the styles give their faces; a run whose
/// face was changed since it was read stays as it is
pub(crate) fn cut_typed_runs(p: &mut Paragraph) {
    fn faces(r: &Run) -> Option<(Option<&str>, &str)> {
        let k = r.fmt.fonts_kept.as_ref()?;
        let get = |n: &str| k.attrs.iter().find(|(a, _)| a == n).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty());
        let (ea, ascii) = (get("w:eastAsia"), get("w:ascii"));
        // (With the hint, ASCII text takes `w:ascii` only)
        let latin = if r.fmt.hint_ea && ea.is_none() { ascii } else { ascii.or_else(|| get("w:hAnsi")) }?;
        let as_read = r.font.as_deref() == ea || r.font.as_deref() == Some(latin);
        (as_read && ea != Some(latin) && r.fmt.footnote.is_none() && r.fmt.ruby.is_none()).then_some((ea, latin))
    }
    let right = |r: &Run| {
        let Some((ea, latin)) = faces(r) else { return true };
        let want = r.font.as_deref() == ea;
        debug_assert!(want || r.font.as_deref() == Some(latin));
        // An empty paragraph is as high as its mark, whose face the hint decides
        if r.text.is_empty() {
            return r.fmt.hint_ea == want;
        }
        r.text.chars().all(|c| c == ' ' || crate::font::east_asian_slot(c, r.fmt.hint_ea) == want)
    };
    if p.runs.iter().all(right) {
        return;
    }
    let mut cut: Vec<Run> = Vec::with_capacity(p.runs.len() + 2);
    for r in std::mem::take(&mut p.runs) {
        if right(&r) {
            cut.push(r);
            continue;
        }
        let (ea, latin) = faces(&r).map(|(e, l)| (e.map(str::to_string), l.to_string())).expect("a run that is not right has faces");
        if r.text.is_empty() {
            cut.push(Run { font: if r.fmt.hint_ea { ea } else { Some(latin) }, ..r });
            continue;
        }
        for (text, asian) in crate::font::split_by_slot(&r.text, r.fmt.hint_ea) {
            cut.push(Run { text, font: if asian { ea.clone() } else { Some(latin.clone()) }, ..r.clone() });
        }
    }
    p.runs = cut;
}

/// Cuts each run that has no face of its own and holds both East Asian and
/// other characters into pieces that each take one face slot, because Word
/// picks the face per character by its block (ECMA-376 17.3.2.26). Only the
/// layout copy is cut; the document being saved keeps its runs whole.
pub fn cut_mixed_runs(p: &mut Paragraph) {
    cut_typed_runs(p);
    // The line of an empty paragraph after a raised letter is as high as when the file is opened
    if p.runs.iter().all(|r| r.text.is_empty() && r.fmt.footnote.is_none()) {
        for r in &mut p.runs {
            (r.fmt.superscript, r.fmt.subscript) = (false, false);
        }
    }
    let mut cut: Vec<Run> = Vec::with_capacity(p.runs.len());
    for r in std::mem::take(&mut p.runs) {
        // (A run of an odt that was found to be East Asian is not cut again by Word's rule)
        if r.font.is_none() && r.fmt.footnote.is_none() && !r.fmt.explicit.asian && r.text.chars().count() > 1 {
            let pieces = crate::font::split_by_slot(&r.text, false);
            if pieces.len() > 1 {
                for (t, _) in pieces {
                    let mut q = r.clone();
                    q.text = t;
                    cut.push(q);
                }
                continue;
            }
        }
        cut.push(r);
    }
    p.runs = cut;
}

/// **A run outside the East Asian blocks that names no face takes the
/// document's Latin default** (`w:docDefaults` `w:ascii`, or the theme face
/// it names), not the East Asian default `Document::font` holds
/// (ECMA-376 17.3.2.26 for the slots, 17.7.2 for the order of the layers).
/// A footer paragraph whose style names only `w:eastAsia` printed
/// "www.companywebsite.com" in the substitute of MS Mincho, where Word
/// draws Microsoft Sans Serif, the minor theme face (2026-10-17)
fn latin_default(p: &mut Paragraph, latin: Option<&str>) {
    let Some(latin) = latin else { return };
    cut_mixed_runs(p);
    for r in p.runs.iter_mut() {
        if r.font.is_none() && !r.text.is_empty() && !r.fmt.explicit.asian && !crate::font::east_asian_text(&r.text, false) {
            r.font = Some(latin.to_string());
        }
    }
}

/// **A header or footer part with blocks, made ready to lay out**: a little
/// document of its own, carrying the document's styles and defaults, with
/// the page marks replaced by `num` and `tot`, the styles worn, and the
/// East Asian default kept from ASCII text ([`latin_default`]).
fn hf_little_doc(hf: &HeadFoot, base_pt: f32, old_one: Option<&Document>, num: &str, tot: &str) -> Document {
    // The part's paragraphs name the document's styles, so the little
    // document they are laid out in carries them and the document's own
    // defaults (ECMA-376 17.7.2). It had none at all until 2026-09-21, and
    // the footer of Word's invoice template 0644da1f came out 31pt high:
    // `[Company]` at the document's 10pt instead of the `Organization`
    // style's 18pt, and every line 18pt tall instead of the single spacing
    // the `Footer` style asks for
    let mut doc = match old_one {
        Some(d) => Document {
            size_pt: d.size_pt.or(Some(base_pt)),
            styles: d.styles.clone(),
            styles_new: d.styles_new.clone(),
            list_defs: d.list_defs.clone(),
            kinsoku_rules: d.kinsoku_rules.clone(),
            font: d.font.clone(),
            font_latin: d.font_latin.clone(),
            color: d.color.clone(),
            space_after_pt: d.space_after_pt,
            line_spacing: d.line_spacing,
            theme_colors: d.theme_colors.clone(),
            ind_default: d.ind_default.clone(),
            odf_source: d.odf_source,
            odf_default: d.odf_default.clone(),
            odf_compat: d.odf_compat.clone(),
            odf_grid_squared: d.odf_grid_squared,
            no_html_auto_space: d.no_html_auto_space,
            ..Default::default()
        },
        None => Document { size_pt: Some(base_pt), ..Default::default() },
    };
    doc.blocks = hf.blocks.clone();
    let mut put_in = |p: &mut Paragraph| put_page_numbers(&mut p.runs, num, tot, old_one.is_some_and(|d| d.odf_source));
    for b in doc.blocks.iter_mut() {
        match b {
            Block::Para(p) => put_in(p),
            Block::Table(t) => t.for_each_paragraph_mut(&mut put_in),
        }
    }
    // The styles have to be worn before the part is laid out; `layout`
    // reads a style's size and face but not its spacing
    let mut doc = crate::theme::compose(&doc, &crate::theme::default_theme());
    let latin = doc.font_latin.clone();
    for b in doc.blocks.iter_mut() {
        match b {
            Block::Para(p) => latin_default(p, latin.as_deref()),
            Block::Table(t) => t.for_each_paragraph_mut(&mut |p| latin_default(p, latin.as_deref())),
        }
    }
    doc
}

/// **The content of a text box laid out as the body is**, at the inner width of the box
/// (ECMA-376 21.1.2.1.1: the box's width less `lIns` and `rIns`). The result is a sheet of
/// its own whose origin is the top left of the text area: x from the left of the area, y from
/// its top. `num` and `tot` replace the page number fields. The styles, faces and defaults
/// are the document's (`old_one`)
pub fn layout_text_box(
    blocks: &[Block],
    m: &Metrics,
    inner_w_mm: f32,
    base_pt: f32,
    old_one: Option<&Document>,
    num: &str,
    tot: &str,
) -> Sheet {
    let hf = HeadFoot { blocks: blocks.to_vec(), ..Default::default() };
    let mut doc = hf_little_doc(&hf, base_pt, old_one, num, tot);
    // LibreOffice does not put the text of a shape or a frame on the grid of the page (MEASURED on
    // 26.8.3.1, 2026-12-26, standard mode: 15.2pt lines of 10.5pt text on a grid of 18pt)
    if let Some(p) = doc.page.as_mut().filter(|_| old_one.is_some_and(|d| d.odf_source && !d.odf_grid_squared)) {
        p.line_pitch_pt = 0.0;
    }
    let frame = Frame { measure_mm: inner_w_mm.max(1.0), line_height_mm: LINE_MM, y0_mm: 0.0 };
    layout(&doc, m, &frame)
}

/// A sheet moved by (`dx`, `dy`) mm: what [`layout_text_box`] gives, put in its place on a page
pub fn sheet_moved(tmp: Sheet, dx: f32, dy: f32) -> Sheet {
    let mut out = Sheet::default();
    copy_onto(tmp, dx, dy, &mut out);
    out
}

/// The faces the runs of `blocks` are laid out in, as (face name, bold, italic), each once
/// ([`hf_faces`] for the blocks of a text box)
pub fn blocks_faces(doc: &Document, blocks: &[Block]) -> Vec<(String, bool, bool)> {
    let hf = HeadFoot { blocks: blocks.to_vec(), ..Default::default() };
    let d = hf_little_doc(&hf, doc.base_pt(), Some(doc), "1", "1");
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    let mut take = |p: &Paragraph| {
        for r in &p.runs {
            if let Some(f) = r.font.as_ref().filter(|_| !r.text.is_empty()) {
                let k = (f.clone(), r.fmt.bold, r.fmt.italic);
                if !out.contains(&k) {
                    out.push(k);
                }
            }
        }
    };
    for b in &d.blocks {
        match b {
            Block::Para(p) => take(p),
            Block::Table(t) => t.all_paragraphs().into_iter().for_each(&mut take),
        }
    }
    out
}

/// **The part with the styles of an ODF document put under its paragraphs**, for
/// [`hf_push_mm`]: the paragraphs of an odt hold what their own properties say, and their
/// style's size, face and spacing come with the composing that the part gets when it is laid
/// out (2026-11-11).
pub fn hf_composed(hf: &HeadFoot, base_pt: f32, old_one: &Document) -> HeadFoot {
    let d = hf_little_doc(hf, base_pt, Some(old_one), "1", "1");
    HeadFoot { blocks: d.blocks, ..hf.clone() }
}

/// **The faces the runs of the document's headers and footers will be laid
/// out in**, as (face name, bold, italic), each once: what the part's own
/// runs name, what its styles name, and the document's Latin default for
/// ASCII text. The faces are only known once a part is laid out, so the
/// printing side asks here to have them ready before it writes the pages
/// (2026-10-17).
pub fn hf_faces(doc: &Document) -> Vec<(String, bool, bool)> {
    let mut parts: Vec<&HeadFoot> = vec![&doc.header, &doc.footer];
    parts.extend(doc.first_header.iter().chain(doc.first_footer.iter()));
    for h in doc.sect_hf.values() {
        parts.extend([&h.header, &h.footer]);
        parts.extend(h.first_header.iter().chain(h.first_footer.iter()));
    }
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    let mut take = |p: &Paragraph| {
        for r in &p.runs {
            if let Some(f) = r.font.as_ref().filter(|_| !r.text.is_empty()) {
                let k = (f.clone(), r.fmt.bold, r.fmt.italic);
                if !out.contains(&k) {
                    out.push(k);
                }
            }
        }
    };
    let base_pt = doc.base_pt();
    for hf in parts {
        if hf.blocks.is_empty() {
            for p in &hf.paragraphs {
                let mut p = p.clone();
                latin_default(&mut p, doc.font_latin.as_deref());
                take(&p);
            }
            continue;
        }
        let d = hf_little_doc(hf, base_pt, Some(doc), "1", "1");
        for b in &d.blocks {
            match b {
                Block::Para(p) => take(p),
                Block::Table(t) => t.all_paragraphs().into_iter().for_each(&mut take),
            }
        }
    }
    out
}

/// The part laid out as a little document, and how far down the page it goes
#[allow(clippy::too_many_arguments)]
fn hf_blocks_sheet(
    hf: &HeadFoot,
    m: &Metrics,
    pg: &PageSetup,
    page_no: usize,
    total: usize,
    footer: bool,
    base_pt: f32,
    old_one: Option<&Document>,
) -> (Sheet, f32) {
    let odf = old_one.is_some_and(|d| d.odf_source);
    let doc = hf_little_doc(hf, base_pt, old_one, &pg.page_fmt.label(page_no), &total.to_string());
    let size_mm = base_pt * PT_TO_MM;
    let frame = Frame { measure_mm: pg.measure_mm(), line_height_mm: LINE_MM, y0_mm: 0.0 };
    let sheet = layout(&doc, m, &frame);
    let out = &sheet.lines;
    // **表の上端を `w:header`(フッターは `w:footer`)の距離に置きます。**
    // 行の箱の上端はベースラインの [`BASE_UP_MM`] 上なので、一番上の行を
    // そこへ送ります。裁判所の特例執行文の申立書(ヘッダーが 3 欄の表)で、
    // Word のベースラインは 54.72pt、こちらは 53.89pt です(0.83pt 差)。
    // フッターは段落の道と同じで、一番下の行の底を距離の所に置きます
    //
    // **The writers draw at `y_mm + dip_mm`**, so the footer keeps the
    // place it had before the print started reading `dip_mm` for these
    // lines: the shift is measured against the drawn baseline, not against
    // `y_mm`. The header's own rule is the box, so it stays on `y_mm`.
    let offset = if let (true, true, Some(d)) = (footer, odf, old_one) {
        // LibreOffice starts the text of a footer under the space at the top of the footer, not
        // at the margin below it, unless the text is higher than that room (MEASURED on
        // 26.8.3.1, 2026-12-26, with heights of 4 to 30mm and spaces of 3 and 10mm)
        let last_table = doc.blocks.iter().rposition(|b| matches!(b, Block::Table(_)));
        let tables = sheet.cell_boxes.iter().map(|c| c.top_mm + c.h_mm).fold(f32::NEG_INFINITY, f32::max);
        let over = if last_table.is_some() && tables.is_finite() { tables + BASE_UP_MM } else { 0.0 };
        let rest = HeadFoot { blocks: doc.blocks[last_table.map_or(0, |i| i + 1)..].to_vec(), ..Default::default() };
        let bare = PageSetup { bottom_mm: 0.0, bottom_fixed: false, footer_mm: 0.0, footer_gap_mm: 0.0, ..*pg };
        let text = over + hf_push_mm(&rest, &bare, d.font.as_deref(), d.font_latin.as_deref(), base_pt, true, &|_| HfStyle { odf: true, odf_below: d.odf_space_below_header(), ..Default::default() });
        pg.h_mm - pg.footer_mm - text.max(pg.bottom_mm - pg.footer_mm - pg.footer_gap_mm) + BASE_UP_MM
    } else if footer {
        let lower = out
            .iter()
            .map(|l| l.y_mm + l.dip_mm)
            .fold(f32::NEG_INFINITY, f32::max);
        pg.h_mm - pg.footer_mm - size_mm * 0.28 - lower
    } else {
        // A picture or a drawn shape standing on the first line rises above
        // its box: its top goes to the header's distance too. The page
        // number box in the header table of Word's business report stands
        // 16.5mm tall on its line and was pushed off the top of the paper
        // (2026-10-16)
        //
        // An odt's header starts at its top edge, where the space before its first
        // paragraph is: the text of a paragraph with 6pt before stands 6pt lower (measured in
        // LibreOffice 25.2)
        let head_at = out
            .iter()
            .map(|l| l.y_mm)
            .chain(odf.then_some(0.0))
            .chain(sheet.images.iter().map(|(_, r, _)| r[1] + BASE_UP_MM))
            .chain(sheet.inline_shapes.iter().map(|(_, r, _)| r[1] + BASE_UP_MM))
            .fold(f32::INFINITY, f32::min);
        pg.header_mm + BASE_UP_MM - head_at
    };
    (sheet, if offset.is_finite() { offset } else { 0.0 })
}

/// A header or footer with the height of its tables, as they are laid out, in `row_mm`: for
/// [`hf_push_mm`], which adds the heights the rows state (`w:trHeight`, 17.4.80). A row that states
/// none is as tall as its text. `None` when every row states its height
pub fn hf_with_table_heights(hf: &HeadFoot, m: &Metrics, pg: &PageSetup, footer: bool, base_pt: f32, old_one: &Document) -> Option<HeadFoot> {
    let open = |t: &Table| (0..t.rows.len()).any(|r| t.row_mm.get(r).is_none_or(|h| *h <= 0.0));
    if !hf.blocks.iter().any(|b| matches!(b, Block::Table(t) if open(t))) {
        return None;
    }
    let (sheet, _) = hf_blocks_sheet(hf, m, pg, 1, 1, footer, base_pt, Some(old_one));
    let mut out = hf.clone();
    let mut n = 0;
    for b in &mut out.blocks {
        let Block::Table(t) = b else { continue };
        let boxes = || sheet.cell_boxes.iter().filter(|c| c.table == n);
        let top = boxes().map(|c| c.top_mm).fold(f32::INFINITY, f32::min);
        let bottom = boxes().map(|c| c.top_mm + c.h_mm).fold(f32::NEG_INFINITY, f32::max);
        if open(t) && bottom > top {
            t.row_mm = vec![bottom - top];
        }
        n += 1;
    }
    Some(out)
}

/// **ヘッダー(フッター)が本文を押し下げる(押し上げる)高さ**(mm)。
///
/// Word は本文の頭を「上の余白」と「ヘッダーの距離 + ヘッダーの高さ」の
/// 高い方に置く(2026-09-09、Word の PDF で測った。岐阜労働局の開示請求書は
/// 上の余白 680 twip = 34pt だが、空のヘッダーの段落 1 つ(10.5pt、13.6pt)が
/// 851 twip = 42.5pt の位置にあるので、本文は 56pt から始まる)。
/// 返りは本文の頭(下端)を置く、用紙の端からの距離。ヘッダーが無ければ余白そのまま
/// **What a paragraph style gives a header or footer paragraph**, for
/// [`hf_push_mm`]. The header and footer parts are not composed the way the
/// body is, so the caller looks the style up (following `w:basedOn`, with
/// the document defaults under it) and hands the result over.
#[derive(Debug, Clone, Default)]
pub struct HfStyle {
    /// The size the style names, for a paragraph whose runs name none.
    /// Word's ticket template has an empty footer in the `Footer` style,
    /// which is 2pt there; taking the document's 18pt instead left 20pt of
    /// the paper unused and split a table that fits (2026-09-20)
    pub size_pt: Option<f32>,
    /// The style's spacing before and after and its line spacing
    /// (`w:pPr/w:spacing`, ECMA-376 17.3.1.33)
    pub para: StyleParaLook,
    /// The document is an ODF file: a header or footer is as tall as LibreOffice makes it
    /// (see `hf_push_mm`)
    pub odf: bool,
    /// [`Document::odf_space_below_header`]
    pub odf_below: bool,
}

pub fn hf_push_mm(
    hf: &HeadFoot,
    pg: &PageSetup,
    font: Option<&str>,
    latin: Option<&str>,
    base_pt: f32,
    footer: bool,
    style: &dyn Fn(Option<&str>) -> HfStyle,
) -> f32 {
    let margin = if footer { pg.bottom_mm } else { pg.top_mm };
    // **No header, or an empty one, takes no room.** Word sometimes makes
    // room for a header a document does not have (47.4pt in the business
    // plan e22e6b47) and sometimes not, with nothing in the file to tell
    // which. This engine starts the body at the margin; it is our rule, not
    // Word's (decided 2026-09-23, see `an_empty_header_takes_no_room`).
    // A negative (fixed) margin is not pushed by a header either
    if (hf.paragraphs.is_empty() && hf.blocks.is_empty())
        || (if footer { pg.bottom_fixed } else { pg.top_fixed })
    {
        return margin;
    }
    let em = crate::font::line_em(font).unwrap_or(1.292);
    // **半角だけ(か空)の段落は欧文の書体の行送り**(2026-09-09、Word の PDF で
    // 測った)。裁判所の訴状のフッターは「1」と空の段落で、Word は Century の
    // 14.6pt で 2 行送る(ＭＳ 明朝なら 15.5pt)。1.8pt の差で本文の最後の行が
    // 次の頁へ押されていた
    let em_latin = crate::font::line_em(latin).unwrap_or(1.22);
    // **A paragraph is as tall as its spacing before, its line and its
    // spacing after** (`w:spacing`, ECMA-376 17.3.1.33), read from the
    // paragraph and then its style. We counted the line alone. The footer
    // of the business plan e22e6b47 is one `Footer` paragraph that takes
    // 8pt before from `Normal`: 19.15pt tall, not 11.15pt, so its top is
    // 751.25pt down the page and the body has to end above it. We let the
    // text run to 755.1pt, 3.8pt into the footer, where Word sends the
    // paragraph to the next page (2026-09-23)
    let para_h_mm = |p: &Paragraph, last: bool| -> f32 {
        let st = style(p.style_id.as_deref());
        let pt = p.runs.iter().filter_map(|r| r.size_pt).fold(0.0f32, f32::max);
        let pt = if pt > 0.0 { pt } else { st.size_pt.unwrap_or(base_pt) };
        let half_width = p.runs.iter().all(|r| r.text.is_ascii());
        let natural_h = pt * if half_width && latin.is_some() { em_latin } else { em };
        // **ODF: the line's natural height comes from the face the letters are drawn in**
        // (the run's face once the stand-in is applied), the biggest of the runs; the mark of
        // an empty paragraph stands for it
        let natural_h = if st.odf {
            let mut nat: Option<f32> = None;
            for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
                let e = crate::font::line_em(r.font.as_deref().or(font)).unwrap_or(em);
                let h = r.size_pt.unwrap_or(pt) * e;
                nat = Some(nat.map_or(h, |n: f32| n.max(h)));
            }
            nat.unwrap_or_else(|| {
                let (mf, ms) = p.mark.as_ref().map_or((None, None), |m| (m.font.as_deref(), m.size_pt));
                let e = crate::font::empty_line_em(mf.or_else(|| p.runs.first().and_then(|r| r.font.as_deref())).or(font)).unwrap_or(em);
                ms.unwrap_or(pt) * e
            })
        } else {
            natural_h
        };
        let row_text = match p.line_pt.or(if p.line_spacing > 0.0 { None } else { st.para.line_pt }) {
            Some((v, true)) => v,
            Some((v, false)) => v.max(natural_h),
            None => {
                let w_ratio = if p.line_spacing > 0.0 { p.line_spacing } else { st.para.line_spacing.unwrap_or(1.0) };
                // **ODF: the last line of the part is its natural height** when the proportional
                // spacing is over 100% (below it every line is scaled); the lines before it are scaled (measured in
                // LibreOffice 25.2: one 9pt paragraph at 108% is 10.5pt, two with 6pt after are
                // 27.8pt, two at 150% with 6pt before and after 44.3pt)
                if st.odf && last && w_ratio >= 1.0 { natural_h } else { natural_h * w_ratio }
            }
        };
            let space_above = if p.before_explicit || p.space_before_pt > 0.0 {
            p.space_before_pt
        } else {
            st.para.space_before_pt.unwrap_or(0.0)
        };
        let after = if p.after_explicit || p.space_after_pt > 0.0 {
            p.space_after_pt
        } else {
            st.para.space_after_pt.unwrap_or(0.0)
        };
        // **ODF: the space after the last paragraph is counted, and what its line spacing adds, when
        // the file says `HeaderSpacingBelowLastPara`**, as every docx LibreOffice converts does
        // (sw/source/core/layout/flowfrm.cxx, SwFlowFrame::CalcLowerSpace); not otherwise
        let after = match (st.odf && last, st.odf_below) {
            (true, false) => 0.0,
            (true, true) => {
                let times = p.line_pt.is_none() && st.para.line_pt.is_none();
                let more = if p.line_spacing > 0.0 { p.line_spacing } else { st.para.line_spacing.unwrap_or(1.0) } - 1.0;
                after + if times { more.max(0.0) * pt * 1.15 } else { 0.0 }
            }
            _ => after,
        };
        // (Its border and the room inside it are: 1pt each over the footer of a newsletter)
        let border = if st.odf { p.border.top_pt() + if p.border.bottom { p.border.bottom_pt() } else { 0.0 } } else { 0.0 };
        (space_above + border + row_text + after) * PT_TO_MM
    };
    let edge_mm = if footer { pg.footer_mm } else { pg.header_mm };
    let gap = if pg.gap_gives[usize::from(footer)] {
        0.0
    } else if footer {
        pg.footer_gap_mm
    } else {
        pg.header_gap_mm
    };
    // A part made of a table is measured from its rows' heights. Its
    // paragraphs are measured the same way as a part without a table:
    // measuring them with the East Asian face alone made the header of
    // Word's business plan template taller and cost the file a page
    // (2026-09-21)
    if !hf.blocks.is_empty() {
        let n = hf.blocks.len();
        let heights: f32 = hf
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| match b {
                Block::Table(t) => t.row_mm.iter().sum::<f32>(),
                Block::Para(p) => para_h_mm(p, i + 1 == n),
            })
            .sum();
            return margin.max(edge_mm + heights + gap);
    }
    let n = hf.paragraphs.len();
    let heights: f32 = hf.paragraphs.iter().enumerate().map(|(i, p)| para_h_mm(p, i + 1 == n)).sum();
    margin.max(edge_mm + heights + gap)
}

/// Vertical writing (K4): folds the lines laid out horizontally into columns that run from the
/// right to the left.
///
/// A line is a column. `vert_x[i]` is the left edge of its column (absolute mm) and `vert_w[i]`
/// its width, the line height of its paragraph; a glyph is centred in it. `Line.y_mm` is the top
/// of the body on its physical page and `Cell.x_mm` the distance from the top. A ruby line (a
/// quarter of a line above its base) stands at the right shoulder of its base column.
/// Punctuation takes its vertical form (an approximation of the font's `vert` feature). Tables
/// and columns are not combined with it (the caller avoids them), and an explicit page break is
/// folded into a column break.
pub fn fold_vertical(sheet: &mut Sheet, pg: &PageSetup, y0_mm: f32, line_mm: f32) {
    sheet.vertical = true;
    let usable_w = (pg.w_mm - pg.left_mm - pg.right_mm).max(line_mm);
    let right = pg.w_mm - pg.right_mm;
    sheet.breaks.clear();
    sheet.vert_x = Vec::with_capacity(sheet.lines.len());
    sheet.vert_w = Vec::with_capacity(sheet.lines.len());
    // A column is as wide as the line height of its paragraph (a 54 pt title is wider than the
    // body), and the glyphs are centred in it. The layout laid the lines out one under the other
    // at their own heights, so a line's `y` from the first one is how far its column's right edge
    // is from the right margin. A column that would cross the left margin starts a new page.
    let lh_of: std::collections::HashMap<u32, f32> =
        sheet.vert_lh.iter().map(|&(y, h)| (y.to_bits(), h)).collect();
    let height = |y: f32| lh_of.get(&y.to_bits()).copied().unwrap_or(line_mm);
    // (page, right edge of the column's box from the right margin, width) for the lines of the body
    let mut place: Vec<Option<(usize, f32, f32)>> = vec![None; sheet.lines.len()];
    let (mut page, mut base_y) = (0usize, y0_mm);
    let mut max_page = 0usize;
    for (i, line) in sheet.lines.iter().enumerate() {
        if !line.from_body {
            continue;
        }
        let w = height(line.y_mm).min(usable_w);
        if line.y_mm - base_y + w > usable_w + 0.01 {
            page += 1;
            base_y = line.y_mm;
        }
        max_page = max_page.max(page);
        place[i] = Some((page, line.y_mm - base_y, w));
    }
    // The body line a ruby line belongs to: the first one at or under it
    let body_ys: Vec<(f32, usize)> =
        sheet.lines.iter().enumerate().filter(|(_, l)| l.from_body).map(|(i, l)| (l.y_mm, i)).collect();
    let base_of = |y: f32| -> Option<usize> {
        body_ys.iter().find(|(by, _)| *by >= y - 0.01).map(|&(_, i)| i).or(body_ys.last().map(|&(_, i)| i))
    };
    let marks = mark_lines(sheet);
    for i in 0..sheet.lines.len() {
        // A line of a table cell stays where the layout put it, horizontal and inside its cell
        // (`vert_w` -1): the table itself is not turned into vertical writing, and its text
        // must not be folded into the columns of the body (the cells overlapped there)
        if place[i].is_none() && sheet.lines[i].cell.is_some() {
            sheet.vert_x.push(0.0);
            sheet.vert_w.push(-1.0);
            continue;
        }
        let (pg_no, left, width) = match place[i] {
            Some((p, off, w)) => (p, right - off - w, w),
            None => {
                // a ruby line: stands at the right shoulder of its base glyphs, which are centred
                // in the base's column
                let Some(b) = base_of(sheet.lines[i].y_mm) else {
                    sheet.vert_x.push(right - line_mm);
                    sheet.vert_w.push(0.0);
                    continue;
                };
                let (p, off, w) = place[b].unwrap_or((0, 0.0, line_mm));
                let em = sheet.lines[b].cells.iter().map(|c| c.size_pt).fold(0.0f32, f32::max) * PT_TO_MM;
                max_page = max_page.max(p);
                sheet.vert_x.push(right - off - w + (w + em) / 2.0);
                sheet.vert_w.push(0.0);
                sheet.lines[i].y_mm = p as f32 * pg.h_mm + pg.top_mm;
                for c in &mut sheet.lines[i].cells {
                    c.ch = vertical_form(c.ch);
                }
                continue;
            }
        };
        sheet.vert_x.push(left);
        sheet.vert_w.push(width);
        let line = &mut sheet.lines[i];
        line.y_mm = pg_no as f32 * pg.h_mm + pg.top_mm;
        for c in &mut line.cells {
            c.ch = vertical_form(c.ch);
        }
    }
    for (note, at) in sheet.notes.iter_mut().zip(&marks) {
        if let Some(at) = *at {
            note.at_y = sheet.lines[at].y_mm;
        }
    }
    // A drawing anchored in a line moves with it: its anchor goes to the top of the page the
    // line's column is on, and its x is the right edge of that column (a `column` or
    // `character` offset counts from there on a vertical page)
    let near = |y: f32| -> Option<usize> {
        body_ys.iter().min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs())).map(|&(_, i)| i)
    };
    for (_, x, y) in &mut sheet.anchors_at {
        let (page, off) = match near(*y).and_then(|i| place[i]) {
            Some((p, off, _)) => (p, off),
            None => (0, (*y - y0_mm).max(0.0)),
        };
        max_page = max_page.max(page);
        *x = right - off - pg.left_mm;
        *y = page as f32 * pg.h_mm + pg.top_mm + BASE_UP_MM;
    }
    // ページの頭(物理座標)。紙に写す側がこの目印で頁を割る
    sheet.breaks = (1..=max_page).map(|k| k as f32 * pg.h_mm).collect();
}

/// The form a punctuation mark takes in vertical text (an approximation of the font's `vert`
/// feature). Other characters come back unchanged. Shared by the vertical page layout and the
/// drawing of an upright text box.
pub fn vertical_form(c: char) -> char {
    match c {
        '、' => '︑',
        '。' => '︒',
        'ー' => '丨',
        '「' => '﹁',
        '」' => '﹂',
        '『' => '﹃',
        '』' => '﹄',
        '(' => '︵',
        ')' => '︶',
        '…' => '︙',
        other => other,
    }
}

/// The last page whose start is at or above `y`, 0 when there is none. `rising` says the
/// starts rise page by page, which lets the page be found by halving
fn page_index(starts: &[f32], rising: bool, y: f32) -> usize {
    if rising {
        starts.partition_point(|s| y >= *s - 0.01).saturating_sub(1)
    } else {
        let mut k = 0usize;
        for (i, s) in starts.iter().enumerate() {
            if y >= *s - 0.01 {
                k = i;
            }
        }
        k
    }
}

/// 複数ページ(見開き)。巻物のページを横 n 枚ずつ並べる(画面だけの
/// 見え方 — 紙は1ページずつのまま)。offsets は paginate が出したページの
/// 頭(巻物の y)。gap はページの間の空き mm。
/// **座標を変えるだけ**なので、描く側も当たり判定も無変更で効く
/// 巻物を**1ページずつ縦に積む**(印刷モードの折り方)。
///
/// 通常の編集の画面は**切れ目の無い巻物**で、頁の間隔は紙の高さより
/// 詰まっている(余白ぶん)。実測で紙 297mm に対し間隔 260mm — だから
/// 紙の絵をそのまま後ろに敷くと 37mm ずつ重なる。**中身を折り直す**しかない。
///
/// [`fold_pages`](fold_pages) の見開きと違い、**頁ごとに紙が違ってよい**
/// (節で縦から横に変わる文書)。`papers` は頁ごとの用紙で、`offsets` と
/// 同じ数だけ要る。足りない分は最後の紙を使う。
///
/// 返すのは**頁ごとの上端**(折った後の y)。紙の絵はここへ置く。
///
/// `starts` は**各頁に載る最初の行の y**(1枚目は `-∞`)で、どの頁に属するかは
/// これで決める。`offsets`(紙の上端)は最初の行より余白ぶん上にあり、巻物は
/// 空きを詰めて流れるので、境として使うと前の頁の末尾が次の頁へ化ける
/// (2026-08-17、発表の組み方で踏んだ)。頁の中の位置は `offsets` から測る。
pub fn fold_print(
    sheet: &mut Sheet,
    papers: &[PageSetup],
    offsets: &[f32],
    starts: &[f32],
    gap: f32,
) -> Vec<f32> {
    let paper_of = |k: usize| -> PageSetup {
        papers.get(k).copied().or_else(|| papers.last().copied()).unwrap_or_default()
    };
    // 頁ごとの上端を先に積む(紙の高さは頁ごとに違う)
    let mut tops = Vec::with_capacity(offsets.len());
    let mut y = 0.0f32;
    for k in 0..offsets.len().max(1) {
        tops.push(y);
        y += paper_of(k).h_mm + gap;
    }
    if offsets.len() <= 1 {
        return tops;
    }
    // The last page whose start is at or above `y`. The starts rise page by page, so the page is
    // found by halving; a list that does not rise is searched from its start
    let rising = starts.windows(2).all(|w| w[0] <= w[1]);
    let page_of = |y: f32| -> (usize, f32) {
        let k = page_index(starts, rising, y);
        (k, y - offsets[k])
    };
    // 巻物の y → 折った後の y。中身は自分の頁の中の位置を保つ
    let shift = |y: f32| -> f32 {
        let (k, inner) = page_of(y);
        tops[k] + inner
    };
    for line in &mut sheet.lines {
        line.y_mm = shift(line.y_mm);
    }
    for r in &mut sheet.rules {
        let h = r.at[3] - r.at[1];
        r.at[1] = shift(r.at[1]);
        r.at[3] = r.at[1] + h;
    }
    for b in &mut sheet.cell_boxes {
        let h = b.h_mm;
        b.top_mm = shift(b.top_mm);
        b.h_mm = h;
    }
    // **The fills move with the rest** (cell shading, a table style's
    // bands, a paragraph's shading). They were left where the unbroken
    // flow had them, and the pages here are stacked with the paper's full
    // height and a gap, so every page lower down pulled its fills further
    // up. The business plan e22e6b47 showed the black and grey rows of its
    // financial tables behind the text of "Market analysis", pages before
    // the tables themselves (2026-09-23). The print places them by the
    // same page lookup as the rules (`pdfw.rs`), and was right
    for (at, _) in &mut sheet.fills {
        at[1] = shift(at[1]);
    }
    for (_, im, _) in &mut sheet.images {
        let h = im[3];
        im[1] = shift(im[1]);
        im[3] = h;
    }
    for (_, im, _) in &mut sheet.inline_shapes {
        let h = im[3];
        im[1] = shift(im[1]);
        im[3] = h;
    }
    for (_, _, y) in &mut sheet.anchors_at {
        *y = shift(*y);
    }
    // 脚注は「印のある行」を手掛かりに置くので、その y も折る
    for nb in &mut sheet.notes {
        nb.at_y = shift(nb.at_y);
    }
    sheet.breaks = tops.iter().skip(1).copied().collect();
    tops
}

/// Returns where each page's top left corner stands after the fold: `(x, y)` of the paper, in
/// mm. Whatever is drawn per page and not stored in the sheet (the header and the footer of
/// each page, which are laid out from the page's own part) goes to the corner of its page.
pub fn fold_pages(
    sheet: &mut Sheet,
    pg: &PageSetup,
    offsets: &[f32],
    starts: &[f32],
    n: usize,
    gap: f32,
) -> Vec<(f32, f32)> {
    let step = pg.w_mm + gap;
    let n_eff = n.max(1);
    let corners: Vec<(f32, f32)> = (0..offsets.len().max(1))
        .map(|k| if n <= 1 { (0.0, offsets.get(k).copied().unwrap_or(0.0)) } else { ((k % n_eff) as f32 * step, (k / n_eff) as f32 * pg.h_mm) })
        .collect();
    if n <= 1 || offsets.len() <= 1 {
        return corners;
    }
    // 巻物の y → (ページ番号, ページ内の y)
    let page_of = |y: f32| -> (usize, f32) {
        let mut k = 0usize;
        for (i, s) in starts.iter().enumerate() {
            if y >= *s - 0.01 {
                k = i;
            }
        }
        (k, y - offsets[k])
    };
    let shift = |y: f32| -> (f32, f32) {
        let (k, inner) = page_of(y);
        // 横は列、縦は段(行送りの巻物ではなく物理ページの高さで積む)
        ((k % n) as f32 * step, (k / n) as f32 * pg.h_mm + inner)
    };
    for note in &mut sheet.notes {
        note.at_y = shift(note.at_y).1;
    }
    for line in &mut sheet.lines {
        let (dx, ny) = shift(line.y_mm);
        line.y_mm = ny;
        for c in &mut line.cells {
            c.x_mm += dx;
        }
    }
    for r in &mut sheet.rules {
        let (dx, ny) = shift(r.at[1]);
        let h = r.at[3] - r.at[1];
        r.at[0] += dx;
        r.at[2] += dx;
        r.at[1] = ny;
        r.at[3] = ny + h;
    }
    for (_, b, _) in &mut sheet.images {
        let (dx, ny) = shift(b[1]);
        b[0] += dx;
        b[1] = ny;
    }
    for (_, b, _) in &mut sheet.inline_shapes {
        let (dx, ny) = shift(b[1]);
        b[0] += dx;
        b[1] = ny;
    }
    for (_, x, y) in &mut sheet.anchors_at {
        let (dx, ny) = shift(*y);
        *x += dx;
        *y = ny;
    }
    for cb in &mut sheet.cell_boxes {
        let (dx, ny) = shift(cb.top_mm);
        cb.x_mm += dx;
        cb.top_mm = ny;
    }
    // The fills go with the cell boxes (see `fold_print`)
    for (at, _) in &mut sheet.fills {
        let (dx, ny) = shift(at[1]);
        at[0] += dx;
        at[1] = ny;
    }
    sheet.breaks.clear();
    corners
}

/// **The columns of different widths hold the text of a paragraph back** (`w:equalWidth="0"`,
/// ECMA-376 17.6.4): the paragraph is set at the widest column, and for each narrower column a
/// float takes what is right of the column's width, so that the lines after the end of a column
/// are wrapped again at the width of the next. The first line of the paragraph stands at `y` in
/// column `k`, whose first line is at `y0`; a column is `cap0` high in this page and `span` in the next ones, and its text goes on in the
/// next column with the first line more than `span` below the column's first line (the cut of
/// `fold_columns_at`). The lines are `pitch` apart as in the paragraph's plan, and the floats reach
/// as many columns as `lines` lines need. `right_cell` is the right indent, `h` the height of a line box.
#[allow(clippy::too_many_arguments)]
fn column_floats(pg: &PageSetup, k: usize, y0: f32, cap0: f32, span: f32, y: f32, pitch: f32, right_cell: f32, h: f32, lines: f32) -> Vec<crate::wrap::Float> {
    let n = pg.cols();
    let widest = (0..n).map(|j| pg.column_measure_at(j)).fold(0.0f32, f32::max);
    let pitch = pitch.max(0.5);
    let mut out = Vec::new();
    // the first line of the column the text is in, and the origin the cut is measured from
    let (mut start, mut origin) = (y, y0);
    let columns = (lines * pitch / span).ceil() as usize + n + 1;
    for c in 0..columns {
        // the page the text is in has `cap0`, the pages after it `span`
        let cap = if c < n - k { cap0 } else { span };
        let steps = ((origin + cap - start) / pitch + 1e-4).floor().max(0.0) + 1.0;
        let next = start + steps * pitch;
        let w = pg.column_measure_at((k + c) % n);
        if w < widest - 0.01 {
            // a line belongs to the column its top is in; the float meets a line box that starts
            // in the column, not one that only reaches into it
            let a = start - BASE_UP_MM + h - 0.1;
            let b = next - BASE_UP_MM - 0.1;
            out.push(crate::wrap::Float {
                kind: crate::wrap::FloatKind::Square,
                side: crate::wrap::Side::Left,
                ext: [w - right_cell, widest + 1000.0, a, b.max(a + 0.01)],
                dist: [0.0; 4],
                eff: [0.0; 4],
                page: 0.0,
                clear_above: f32::MIN,
            });
        }
        start = next;
        origin = next;
    }
    out
}

/// **Puts the line numbers into the sheet** (`w:lnNumType`, ECMA-376 17.6.8) after the columns
/// were folded into pages. The lines of the body of every section that asks for numbers are
/// counted: the numbers restart on each page, in each section or never (`restart`), the first
/// line has `start + 1`, a paragraph with `w:suppressLineNumbers` (17.3.1.35) and the lines of
/// tables are left out of the count, and only the multiples of `countBy` are shown. A number
/// stands `distance` left of the text of its column, to the right of its own width. Each is a
/// line of its own that no cursor or selection belongs to.
pub fn number_lines(sheet: &mut Sheet, doc: &Document, m: &Metrics, pg: &PageSetup, pages: &[usize]) {
    // The numbering of each section, from the first to the last
    let mut sects: Vec<LineNum> = Vec::new();
    // and the geometry (columns) of each section
    let mut sect_pgs: Vec<PageSetup> = Vec::new();
    // For each paragraph of the body: where it starts (as the byte `para0` of its lines),
    // its section and whether it is left out
    let mut paras: Vec<(usize, usize, bool)> = Vec::new();
    let mut at = 0usize;
    for b in &doc.blocks {
        if let Block::Para(p) = b {
            paras.push((at, sects.len(), p.flags.suppress_line_numbers == Some(true)));
            at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
            if let Some(sb) = &p.sect {
                sects.push(sb.page.line_num);
                sect_pgs.push(sb.page);
            }
        }
    }
    sects.push(doc.page.map_or(pg.line_num, |p| p.line_num));
    sect_pgs.push(if sect_pgs.is_empty() { *pg } else { doc.page.unwrap_or(*pg) });
    if doc.vertical || sects.iter().all(|s| s.count_by == 0) {
        return;
    }
    let mut out: Vec<Line> = Vec::new();
    let (mut count, mut last_page, mut last_sect) = (0u32, usize::MAX, usize::MAX);
    for (li, line) in sheet.lines.iter().enumerate() {
        if !line.from_body || line.para0 == usize::MAX || line.cell.is_some() || line.cells.is_empty() {
            continue;
        }
        let Some(&(_, si, off)) = paras.iter().rev().find(|(b, _, _)| *b <= line.para0) else { continue };
        if off {
            continue;
        }
        let ln = sects[si.min(sects.len() - 1)];
        let pg = &sect_pgs[si.min(sect_pgs.len() - 1)];
        let n = pg.cols();
        // The page of the line: the pagination when the caller has it, else the breaks
        let page = pages.get(li).copied().unwrap_or_else(|| sheet.breaks.iter().filter(|b| **b <= line.y_mm + 0.01).count());
        if ln.count_by == 0 {
            last_page = page;
            last_sect = si;
            continue;
        }
        if si != last_sect && ln.restart == 1 {
            count = 0;
        }
        if page != last_page && ln.restart == 0 {
            count = 0;
        }
        last_page = page;
        last_sect = si;
        count += 1;
        let number = ln.start + count;
        if ln.count_by > 1 && !number.is_multiple_of(ln.count_by as u32) {
            continue;
        }
        // The column the line stands in: the last one that starts at or left of its text
        let x_line = line.cells[0].x_mm;
        let col = (0..n).rev().find(|k| pg.column_x(*k) <= x_line + 0.01).unwrap_or(0);
        let size = line.cells[0].size_pt;
        let text = number.to_string();
        let width: f32 = text.chars().map(|c| m.advance_mm(c, size)).sum();
        let mut x = pg.column_x(col) - ln.distance(n) - width;
        let mut cells = Vec::new();
        for c in text.chars() {
            let w = m.advance_mm(c, size);
            cells.push(Cell { ch: c, x_mm: x, w_mm: w, size_pt: size, off: 0, fmt: Default::default(), font: None, kern_mm: 0.0 });
            x += w;
        }
        out.push(Line { cells: cells.into(), y_mm: line.y_mm, from_body: false, x0_mm: pg.column_x(col) - width - ln.distance(n), byte0: 0, cell: None,
                        para0: usize::MAX, keep_next: false, keep_lines: false, widow: false, dip_mm: line.dip_mm, foot_mm: None, before_mm: 0.0, head: 0 });
    }
    sheet.lines.extend(out);
}

/// Whether any section of the document asks for line numbers (`w:lnNumType` with `w:countBy`)
pub fn has_line_numbers(doc: &Document) -> bool {
    doc.page.is_some_and(|p| p.line_num.count_by > 0)
        || doc.blocks.iter().any(|b| matches!(b, Block::Para(p) if p.sect.as_ref().is_some_and(|s| s.page.line_num.count_by > 0)))
}

/// 表を組む。戻り値は表の下の、次のベースライン。
///
/// セル結合を含めて組む:
/// - 横(gridSpan): セルが複数の格子を占め、幅はその合計
/// - 縦(vMerge): Continue のセルは描かず、Start のセルが行をまたいで延びる
///
/// 罫線は「格子」ではなく**結合後のセルの縁**に引く — 結合の中を
/// 線が横切ると、様式の枠が壊れて見える。
// 上と同じ理由で束ねません
#[allow(clippy::too_many_arguments)]
/// **0 を原点に組んだ紙面を、(dx, dy) だけずらして写す。** セルの中の表
/// ([`Paragraph::nested`])は先に 0 を上端に組んでおき、位置が決まってから
/// これで本体の紙面へ移します
fn copy_onto(tmp: Sheet, dx: f32, dy: f32, sheet: &mut Sheet) {
    for mut ln in tmp.lines {
        ln.y_mm += dy;
        ln.x0_mm += dx;
        for c in &mut ln.cells {
            c.x_mm += dx;
        }
        sheet.lines.push(ln);
    }
    for r in tmp.rules {
        sheet.rules.push(Rule { at: [r.at[0] + dx, r.at[1] + dy, r.at[2] + dx, r.at[3] + dy], pt: r.pt, rgb: r.rgb, dash: r.dash });
    }
    for (b, c) in tmp.fills {
        sheet.fills.push(([b[0] + dx, b[1] + dy, b[2], b[3]], c));
    }
    for mut cb in tmp.cell_boxes {
        cb.x_mm += dx;
        cb.top_mm += dy;
        sheet.cell_boxes.push(cb);
    }
    for (im, b, fill) in tmp.images {
        sheet.images.push((im, [b[0] + dx, b[1] + dy, b[2], b[3]], fill));
    }
    for (xml, b, parts) in tmp.inline_shapes {
        sheet.inline_shapes.push((xml, [b[0] + dx, b[1] + dy, b[2], b[3]], parts));
    }
    for (a, x, y) in tmp.anchors_at {
        sheet.anchors_at.push((a, x + dx, y + dy));
    }
    for mut n in tmp.notes {
        n.at_y += dy;
        sheet.notes.push(n);
    }
    sheet.keep_rows.extend(tmp.keep_rows);
    sheet.roomy_rows.extend(tmp.roomy_rows);
}

/// Whether a paragraph has anything that prints: a character, the mark of a note, a picture or a
/// drawing. An empty paragraph shows only its paragraph mark
fn paragraph_prints(p: &Paragraph) -> bool {
    p.runs.iter().any(|r| !r.text.is_empty() || r.fmt.footnote.is_some())
        || !p.images.is_empty()
        || !p.images_new.is_empty()
        || !p.anchors.is_empty()
        || p.nested.is_some()
}

/// The width a cell's content takes when no line is broken (mm), with the
/// cell's margins: the "maximum content width" of ECMA-376 Part 1, 17.18.87.
/// Each paragraph is broken on a very wide measure and its longest line taken.
/// `notes` is a copy, so measuring does not move the note numbers
#[allow(clippy::too_many_arguments)]
fn cell_content_mm(cell: &Cellbox, table: &Table, m: &Metrics, doc: &Document, base: f32,
                   mut notes: NoteCount, squeeze: bool, text_of: f32) -> f32 {
    let old_one = table.cell_mar_mm.unwrap_or([CELL_PAD_V, CELL_PAD, CELL_PAD_V, CELL_PAD]);
    let pad: [f32; 4] = match cell.mar_mm {
        Some(mm) => [0, 1, 2, 3].map(|i| if mm[i] == crate::doc::MARGIN_UNSTATED { old_one[i] } else { mm[i] }),
        None => old_one,
    };
    let mut widest = 0.0f32;
    for para in &cell.paragraphs {
        if para.nested.is_some() || cell.text_dir.is_some_and(|d| d.runs_vertical()) {
            continue;
        }
        let pbase = doc.style_pt(para.style_id.as_deref()).unwrap_or(base);
        let side = left_mm(para, pbase * PT_TO_MM).max(0.0) + (para.right_twips as f32) * 25.4 / 1440.0;
        for line in break_para(para, m, 1.0e4, None, false, &mut notes, pbase, squeeze, text_of,
                               doc.wrap_trail_spaces, &doc.kinsoku_rules) {
            // The letters are not placed yet: add up their advances
            let w: f32 = line.iter().map(|c| c.w_mm).sum();
            widest = widest.max(w + side);
        }
    }
    // A hair more than the sum: a line exactly as wide as the measure was
    // broken before its last letter (rounding), "場所" in the test minutes
    widest + pad[1] + pad[3] + 0.1
}

/// **The room of the line above row `ri` of a table of an odt** (mm); `ri` = the number of rows is
/// the line under the last one. It is the widest line that a cell states at that edge, and all the
/// cells of the row stand under it. MEASURED on LibreOffice 26.8.3.1 (2026-12-26): a 3pt line above
/// one cell of three moves the text of all three by 3pt. The covered cells under a merged cell
/// count with the lines of their own style, and the line below a merged cell counts at the end of
/// its FIRST row, not of its last
fn odf_row_rule(table: &Table, ri: usize) -> f32 {
    let above = ri.checked_sub(1).map_or(0.0, |r| odf_row_edge(table, r, true));
    odf_row_edge(table, ri, false).max(above)
}

/// Whether a row of an odt keeps with the next one: under `TableRowKeep` LibreOffice takes "keep
/// with next" of the first paragraph of the first cell for the row, which is then not divided
/// either (MEASURED on 26.8.3.1, 2026-12-26; not for a table inside a cell)
fn odf_row_keeps(doc: &Document, table: &Table, no: usize, ri: usize) -> bool {
    let on = doc.odf_compat.as_ref().is_some_and(|c| c.iter().any(|(n, _, v)| n == "TableRowKeep" && v == "true"));
    let first = || table.rows.get(ri)?.first()?.paragraphs.first();
    on && no < usize::MAX / 2 && table.float_y_mm.is_none() && first().is_some_and(|p| p.keep_next == Some(true))
}

/// **How high the stated height of row `ri` makes the row of an odt** (mm). MEASURED on LibreOffice
/// 26.8.3.1 (2026-12-26) with rows of 0.22 to 1cm: the height is rounded to a twentieth of a point,
/// and the widest bottom padding of the cells comes on top of it. A fixed height
/// (`style:row-height`) holds the line above the row and the top padding; a least height
/// (`style:min-row-height`) gets the widest sum of the two that a cell of the row itself states,
/// not the line below the row above
fn odf_stated_row(table: &Table, ri: usize) -> f32 {
    const TWIP: f32 = 25.4 / 1440.0;
    let cells = || table.rows.get(ri).into_iter().flatten();
    let own = table.cell_mar_mm.unwrap_or([CELL_PAD_V, CELL_PAD, CELL_PAD_V, CELL_PAD]);
    let pad = |c: &Cellbox, k: usize| c.mar_mm.map(|m| m[k]).filter(|v| *v != crate::doc::MARGIN_UNSTATED).unwrap_or(own[k]);
    let foot = cells().map(|c| pad(c, 2)).fold(0.0, f32::max);
    let head = if table.row_exact.get(ri).copied().unwrap_or(false) {
        0.0
    } else {
        cells().map(|c| odf_cell_edge(table, ri, c, false) * PT_TO_MM + pad(c, 0)).fold(0.0, f32::max)
    };
    (table.row_mm.get(ri).copied().unwrap_or(0.0) / TWIP).round() * TWIP + foot + head
}

/// The widest line (mm) that the cells of row `ri` state above themselves, or `below`
fn odf_row_edge(table: &Table, ri: usize, below: bool) -> f32 {
    table.rows.get(ri).into_iter().flatten().map(|c| odf_cell_edge(table, ri, c, below)).fold(0.0, f32::max) * PT_TO_MM
}

/// The line (pt) that a cell of row `ri` states above itself, or `below`
fn odf_cell_edge(table: &Table, ri: usize, c: &Cellbox, below: bool) -> f32 {
    let tb = &table.borders;
    let (on, k) = match below {
        true if ri + 1 >= table.rows.len() => (tb.bottom, 2),
        false if ri == 0 => (tb.top, 0),
        _ => (tb.inside_h, 4),
    };
    if c.v_merge == VMerge::Continue {
        return c.covered_rules_pt.map_or(0.0, |r| r[below as usize]);
    }
    let (side, own) = if below { (c.borders.bottom, c.borders.bottom_pt) } else { (c.borders.top, c.borders.top_pt) };
    let (on, w) = side.map_or((on, tb.pt[k]), |s| (s, own));
    if !on { 0.0 } else if w > 0.0 { w } else { BORDER_PT }
}

/// **The number of the `n`th (1 based) table inside the cells of table `outer`.** The tables of the
/// body are numbered from 0 and those inside cells from `usize::MAX / 2`: 12 bits for each table
/// they are in, so that no two of a document have one number
pub fn nested_table_no(outer: usize, n: usize) -> usize {
    const FIRST: usize = usize::MAX / 2;
    let up = if outer >= FIRST { outer - FIRST } else { outer + 1 };
    FIRST + (up.wrapping_mul(4096).wrapping_add(n) & FIRST)
}

/// 註記のスタイル名 → 紙に出す見出し。
///
/// 読み手は `NOTE: ` を字から外して、どれなのかをスタイルの名前に移します。
/// **紙の上では字しか見えない**ので、組むときに見出しを戻します。
/// 戻さないと、註記が普通の段落に化けます(2026-08-25)。
pub(super) fn admon_heading(name: Option<&str>) -> Option<&'static str> {
    Some(match name? {
        "註記" => "メモ ",
        "ヒント" => "こつ ",
        "重要" => "大事 ",
        "警告" => "警告 ",
        "注意" => "注意 ",
        _ => return None,
    })
}

/// 作業のリストの行を、印・本文・段に割る。
///
/// `* [ ] やること` は `(☐ , "やること", 0)`、`** [x] 済み` は
/// `(☑ , "済み", 1)` です。作業のリストでなければ `None`。
///
/// **紙では ☐ / ☑ で出します。** 記入欄のチェックボックスと同じ字なので、
/// 画面の中で見た目が揃います(2026-08-25。前は `* [ ]` がそのまま
/// 印刷されていました)。
pub fn task_list(p: &Paragraph) -> Option<(&'static str, String, u8)> {
    if p.style_id.as_deref() != Some("チェック") {
        return None;
    }
    let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
    // 印は `*` でも `-`(Markdown の書き方)でもよい
    let head = text.chars().next().unwrap_or('*');
    let stars = text.chars().take_while(|c| *c == head).count();
    let rest = text.trim_start_matches(head).trim_start();
    let (mark, body) = if let Some(r) = rest.strip_prefix("[x] ").or_else(|| rest.strip_prefix("[X] ")) {
        ("☑ ", r)
    } else {
        ("☐ ", rest.strip_prefix("[ ] ")?)
    };
    Some((mark, body.to_string(), stars.saturating_sub(1) as u8))
}

/// **Takes the source mark of a task item (`* [ ] `) off the runs** of a paragraph that is about
/// to be drawn, and returns the box to draw in its place. The runs keep their looks, and
/// [`Paragraph::hidden_head`] holds how much longer the source mark is than the box
pub fn take_task_mark(p: &mut Paragraph) -> Option<&'static str> {
    let (mark, body, depth) = task_list(p)?;
    let whole: usize = p.runs.iter().map(|r| r.text.len()).sum();
    let cut = whole - body.len();
    let mut left = cut;
    for r in &mut p.runs {
        let n = left.min(r.text.len());
        r.text.drain(..n);
        left -= n;
    }
    p.indent = depth;
    p.hidden_head = cut - mark.len();
    Some(mark)
}

#[cfg(test)]
mod line_break_tests {
    use super::*;

    /// run の書体で幅を測る。知らない名前は主の書体
    #[test]
    fn a_run_font_measures_with_its_own_face() {
        let (serif, _) = crate::font::for_text(None, "あ".chars()).expect("書体");
        let main = crate::font::load(serif).expect("読めない");
        let sans = crate::font::default_generic(&crate::font::default_language(), crate::font::Generic::SansSerif)
            .and_then(|f| crate::font::load(f).ok());
        let Some(sans) = sans else { return };
        let others = vec![("ゴシック".to_string(), sans.clone())];
        let m = Metrics::with_fonts(&main, &others).unwrap();
        let alone = Metrics::new(&sans).unwrap();
        assert_eq!(m.advance_for(Some("ゴシック"), 'W', 12.0), alone.advance_mm('W', 12.0), "run の書体で測っていない");
        assert_eq!(m.advance_for(Some("無い書体"), 'W', 12.0), m.advance_mm('W', 12.0), "知らない名前は主の書体");
    }

    /// 段落の中の改行(`w:br`)で行が切れる。画面も紙も同じ組みを通るので、
    /// ここで切れれば両方で切れる(2026-09-08)
    #[test]
    fn a_line_break_inside_a_paragraph_starts_a_new_line() {
        let (fam, _) = crate::font::for_text(None, "あ".chars()).expect("書体");
        let bytes = crate::font::load(fam).expect("読めない");
        let m = Metrics::new(&bytes).expect("Metrics");
        let mut d = crate::adoc::parse("一行目\n\n二行目\n").expect("読めない");
        if let Some(crate::Block::Para(p)) = d.blocks.first_mut() {
            p.runs.push(crate::Run { text: "\n".into(), size_pt: None, font: None, fmt: Default::default() });
            p.runs.push(crate::Run { text: "続き".into(), size_pt: None, font: None, fmt: Default::default() });
        }
        let sheet = layout(&d, &m, &Frame { measure_mm: 150.0, line_height_mm: LINE_MM, y0_mm: 20.0});
        let texts: Vec<String> = sheet
            .lines
            .iter()
            .filter(|l| l.from_body)
            .map(|l| l.cells.iter().map(|c| c.ch).filter(|c| *c != '\n').collect())
            .collect();
        assert_eq!(texts, vec!["一行目", "続き", "二行目"], "{texts:?}");
        let first = &sheet.lines.iter().find(|l| l.from_body).unwrap().cells;
        assert!(first.last().is_some_and(|c| c.ch == '\n' && c.w_mm == 0.0));
    }
}

#[cfg(test)]
mod odf_picture_line_tests {
    use super::odf_picture_line_mm;

    /// The line of a picture alone in an odt, as LibreOffice 25.2.3.2 sets it (2026-11-11)
    #[test]
    fn a_picture_line_follows_the_proportional_spacing() {
        let pt = 25.4 / 72.0;
        // Under 100%: the picture's height times the factor
        assert!((odf_picture_line_mm(28.35 * pt, 0.0, 0.8) - 22.68 * pt).abs() < 0.01);
        // Over 100%: Liberation Serif 12pt, natural line 13.79pt, at 150% adds 6.9pt
        let natural = 13.79 * pt;
        let got = odf_picture_line_mm(85.04 * pt, natural * 1.5, 1.5);
        assert!((got - 91.94 * pt).abs() < 0.02, "{got}");
        assert_eq!(odf_picture_line_mm(10.0, 5.0, 1.0), 10.0);
    }
}

#[cfg(test)]
mod page_index_tests {
    use super::page_index;

    /// The page found by halving is the page a search from the start finds
    #[test]
    fn halving_finds_the_same_page_as_a_search_from_the_start() {
        let starts = [f32::NEG_INFINITY, 10.0, 10.0, 25.5, 40.0, 40.005, 90.0];
        let mut y = -5.0f32;
        while y < 120.0 {
            assert_eq!(page_index(&starts, true, y), page_index(&starts, false, y), "y = {y}");
            y += 0.37;
        }
        // The edges: just under a start (within the 0.01 the pages are given) and just over
        for s in &starts[1..] {
            for d in [-0.011f32, -0.009, 0.0, 0.009, 0.011] {
                assert_eq!(page_index(&starts, true, s + d), page_index(&starts, false, s + d));
            }
        }
        assert_eq!(page_index(&[], true, 3.0), 0);
        assert_eq!(page_index(&[f32::NEG_INFINITY], true, 3.0), 0);
    }
}
