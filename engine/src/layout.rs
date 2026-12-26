//! **組版。** 文書を、実フォントの字幅で行に組み、置かれた字の座標を返す。
//!
//! 行頭・行末の禁則、欧文の語中で改行しない、段組み、頁割り。

use crate::columns::{foot_mm, mark_lines};
use ttf_parser::Face;

use super::doc::*;

pub struct Metrics<'a> {
    face: Face<'a>,
    upem: f32,
    /// 主の書体の半角の送り(em)の差し替え([`crate::font::hankaku_em`])
    hankaku: Option<f32>,
    /// **run が名乗る書体ごとの顔**(名前 → 顔。2026-09-08)。run の字の幅は
    /// その書体で測る — 前は主の書体1本で測っていて、run の書体が違う所で
    /// 折れる位置が描く字と合わなかった。無い名前は主の顔で測る。
    /// 4つめは半角の送りの差し替え(名前の印 [`crate::font::HANKAKU_MARK`] から)
    others: Vec<(String, Face<'a>, f32, Option<f32>)>,
}

pub(super) const PT_TO_MM: f32 = 25.4 / 72.0;

impl<'a> Metrics<'a> {
    pub fn new(font_data: &'a [u8]) -> Result<Metrics<'a>, String> {
        let face = Face::parse(font_data, 0).map_err(|e| e.to_string())?;
        let upem = face.units_per_em() as f32;
        Ok(Metrics { face, upem, hankaku: None, others: Vec::new() })
    }

    /// **主の書体の半角の送りを差し替える**(em)。字送りの合う書体が無い機械で、
    /// ＭＳ 明朝の文書をヒラギノで組むときに 0.5 を入れる
    pub fn set_hankaku(&mut self, em: Option<f32>) {
        self.hankaku = em;
    }

    /// 主の書体に、run が名乗る書体(名前, 実体)を足した形。読めない物は飛ばす
    pub fn with_fonts(font_data: &'a [u8], others: &'a [(String, Vec<u8>)]) -> Result<Metrics<'a>, String> {
        let mut m = Metrics::new(font_data)?;
        for (name, data) in others {
            if let Ok(face) = Face::parse(data, 0) {
                let upem = face.units_per_em() as f32;
                let (_, hankaku) = crate::font::split_hankaku(name);
                m.others.push((name.clone(), face, upem, hankaku));
            }
        }
        Ok(m)
    }

    /// 1文字の送り幅(mm)。フォントに無い文字は全角の半分で仮置きする。
    pub fn advance_mm(&self, ch: char, size_pt: f32) -> f32 {
        Self::adv(&self.face, self.upem, ch, size_pt, self.hankaku)
    }

    /// Whether the face the run names (or the main face) has a glyph for `ch`
    pub fn covers(&self, font: Option<&str>, ch: char) -> bool {
        let face = font
            .and_then(|n| self.others.iter().find(|(x, ..)| x == n))
            .map(|(_, f, ..)| f)
            .unwrap_or(&self.face);
        face.glyph_index(ch).is_some()
    }

    /// The advance in the face of that name; the main face when there is no name, or no such
    /// face. A letter the named face lacks is drawn in the main face, so it is measured there
    pub fn advance_for(&self, font: Option<&str>, ch: char, size_pt: f32) -> f32 {
        if let Some(name) = font {
            if let Some((_, face, upem, hankaku)) = self.others.iter().find(|(n, ..)| n == name) {
                if face.glyph_index(ch).is_none() && self.face.glyph_index(ch).is_some() {
                    return self.advance_mm(ch, size_pt);
                }
                return Self::adv(face, *upem, ch, size_pt, *hankaku);
            }
        }
        self.advance_mm(ch, size_pt)
    }

    /// **The kerning between two letters** (mm, negative closes them up),
    /// from the face the run names. A face whose half-width advance is
    /// replaced ([`crate::font::hankaku_em`]) is not kerned: its letters are
    /// set on a fixed pitch
    pub fn kern_for(&self, font: Option<&str>, a: char, b: char, size_pt: f32) -> f32 {
        let (face, hankaku) = match font.and_then(|n| self.others.iter().find(|(x, ..)| x == n)) {
            Some((_, face, _, hankaku)) => (face, *hankaku),
            None => (&self.face, self.hankaku),
        };
        if hankaku.is_some() {
            return 0.0;
        }
        crate::font::kern_em(face, a, b) * size_pt * PT_TO_MM
    }

    fn adv(face: &Face<'_>, upem: f32, ch: char, size_pt: f32, hankaku: Option<f32>) -> f32 {
        // 半角の送りの差し替え(ＭＳ 明朝の 0.5em。[`crate::font::hankaku_em`])
        if let Some(em) = hankaku {
            if (' '..='~').contains(&ch) {
                return em * size_pt * PT_TO_MM;
            }
        }
        let adv = face
            .glyph_index(ch)
            .and_then(|g| face.glyph_hor_advance(g))
            .map(|a| a as f32 / upem)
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
pub(super) fn tsume_yoyuu(c: char, w: f32) -> (f32, f32) {
    const TOJI: &str = "、。，．）」』】〕〉》〙〗";
    const HIRAKI: &str = "（「『【〔〈《〘〖";
    const NAKA: &str = "・：；";
    if TOJI.contains(c) {
        (0.0, w / 4.0)
    } else if HIRAKI.contains(c) {
        (w / 4.0, 0.0)
    } else if NAKA.contains(c) {
        (w / 8.0, w / 8.0)
    } else {
        (0.0, 0.0)
    }
}

/// 表の罫線の太さ(pt)。docx の既定 `w:sz="4"`(1/8pt 単位)
pub const KEISEN_PT: f32 = 0.5;

/// 行に入っている約物の、詰められる空きの合計(mm)
pub(super) fn tsume_goukei(cells: &[Cell]) -> f32 {
    cells.iter().map(|c| { let (l, r) = tsume_yoyuu(c.ch, c.w_mm); l + r }).sum()
}

/// **行長に収まるよう約物を詰める。** 字の幅の合計が `avail` を超えて
/// いれば、超えた分を約物の空きから同じ割合で引きます。字の幅(`w_mm`)を
/// 縮め、左へ寄せる分を `x_mm` に(負の値で)置きます — 並べるのは
/// [`narabe`] です。詰めた後の幅の合計を返します
pub(super) fn tsumeru(cells: &mut [Cell], avail: f32, tsume: bool) -> f32 {
    let w: f32 = cells.iter().map(|c| c.w_mm).sum();
    let yoyuu = if tsume { tsume_goukei(cells) } else { 0.0 };
    let wari = if w > avail && yoyuu > 0.0 { ((w - avail) / yoyuu).min(1.0) } else { 0.0 };
    let mut sum = 0.0f32;
    for c in cells.iter_mut() {
        let (l, r) = tsume_yoyuu(c.ch, c.w_mm);
        let (l, r) = (l * wari, r * wari);
        c.x_mm = -l;
        c.w_mm -= l + r;
        sum += c.w_mm;
    }
    sum
}

/// [`tsumeru`] の後で、`x0` から `gap` の字間で字を並べる(開く約物は
/// 寄せた分だけ左に出る)
pub(super) fn narabe(cells: &mut [Cell], x0: f32, gap: f32) {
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
fn odf_spread(cells: &mut [Cell], x0: f32, avail: f32, may_shrink: bool, kin: &KinsokuRules) {
    // (Blanks past the margin do not count)
    let ends = |c: &Cell| matches!(c.ch, ' ' | '\n') || may_shrink && c.ch == '\u{3000}';
    let mut end = cells.iter().rposition(|c| !ends(c)).map_or(0, |i| i + 1);
    let mut room = avail - cells[..end].iter().map(|c| c.w_mm).sum::<f32>();
    if room < 0.0 && end > 1 && kin.hangs(cells[end - 1].ch) {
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
fn on_char_grid(p: &Paragraph, moji: f32) -> bool {
    moji != 0.0 && crate::font::odf_lines() && p.snaps_to_grid()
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
fn word_ni_tsuku(c: char) -> bool {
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
    let down = crate::font::sagari_em(font)?;
    let em = if up { crate::font::empty_okuri_em(font)? - down } else { -down };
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
fn eq_fitted(p: &Paragraph, m: &Metrics, base: f32, moji: f32) -> Option<Paragraph> {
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
        let grid = if moji != 0.0 && p.snaps_to_grid() { moji } else { 0.0 };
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
    p: &Paragraph, m: &Metrics, notes: &mut NoteCount, base: f32, moji: f32,
) -> (Vec<Tok>, std::collections::HashMap<usize, f32>) {
    let (toks, kerns, _) = tokenize_odf(p, m, notes, base, moji, false);
    (toks, kerns)
}

/// [`tokenize`] for either kind of source. `odf` sets the space between East
/// Asian text and Latin letters the way LibreOffice does (see [`auto_space`]);
/// the third result holds the width of that space for each byte offset, which
/// is also part of `kerns`
pub(super) fn tokenize_odf(
    p: &Paragraph, m: &Metrics, notes: &mut NoteCount, base: f32, moji: f32, odf: bool,
) -> (Vec<Tok>, std::collections::HashMap<usize, f32>, std::collections::HashMap<usize, f32>) {
    if let Some(q) = eq_fitted(p, m, base, moji) {
        return tokenize_odf(&q, m, notes, base, moji, odf);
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
    let mut asian = pieces.filter(|_| moji != 0.0).map(|pieces| {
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
        let aki = run.fmt.spacing_pt * PT_TO_MM;
        // **文字グリッド**(2026-09-09)。全角の字は升の幅で送る(字間の指定より強い)
        let masu = if moji != 0.0 && p.snaps_to_grid() { moji } else { 0.0 };
        // 文字の横倍率(`w:w`)。字送りをその倍率にする
        let bai = if run.fmt.w_pct > 0.0 { run.fmt.w_pct / 100.0 } else { 1.0 };
        let okuri = |ch: char, masu: f32| {
            let sizen = (m.advance_for(run.font.as_deref(), ch, rpt) * bai + aki).max(0.0);
            if masu != 0.0 && !ch.is_control() {
                // The grid's space is added to every character, a half-width
                // letter or space too, whatever the size (ECMA-376 17.6.5
                // charSpace; Word 16.0.20527 gave 8.0pt for a 6pt letter and
                // 14.0pt for a 12pt one at charSpace 8192, 2026-11-04)
                (sizen + masu).max(0.0)
            } else {
                sizen
            }
        };
        let mut word: Vec<(char, f32, usize)> = Vec::new();
        let mut moji_it = run.text.chars().peekable();
        // **Font kerning** (`w:kern`, ECMA-376 17.3.2.19): from the size it
        // names up, a letter's advance takes the face's kerning with the
        // next letter of the run. Word applies the `kern` feature of the
        // face: Hiragino Sans W3 closes "と" and "を" by 0.03 em, and a line
        // of the tensho letter that fits in Word by 0.0pt broke a letter
        // early here (2026-09-29). Capitals and a character grid are not
        // kerned (not measured)
        let kern_on = run.fmt.kern.is_some_and(|t| rpt >= t) && !run.fmt.caps && masu == 0.0;
        let mut nth = 0usize;
        while let Some(moto) = moji_it.next() {
            let masu = if asian.as_ref().is_some_and(|v| v.get(nth) == Some(&false)) { 0.0 } else { masu };
            // What a space that is half an em wide has over the one of the face
            let more = if even.as_ref().is_some_and(|v| v.get(nth) == Some(&true)) {
                rpt * PT_TO_MM / 2.0 - m.advance_for(run.font.as_deref(), ' ', rpt) * bai
            } else {
                0.0
            };
            nth += 1;
            // `w:caps` draws the text in capitals; the model keeps the
            // original case and the byte offsets stay those of the original
            // character (one lower-case letter can become two capitals)
            let ue: Vec<char> = if run.fmt.caps { moto.to_uppercase().collect() } else { vec![moto] };
            let ch = ue[0];
            let kern = match moji_it.peek() {
                Some(&next) if kern_on && !matches!(moto, '\t' | '\n') && !matches!(next, '\t' | '\n') => {
                    m.kern_for(run.font.as_deref(), moto, next, rpt) * bai
                }
                _ => 0.0,
            };
            if kern != 0.0 && !gone {
                kerns.insert(off, kern);
            }
            // The grid's extra space is part of the advance too: note it, so
            // the print ends a stretch of text after the character and the
            // next one stands where the layout put it
            if masu != 0.0 && !ch.is_control() && !gone {
                *kerns.entry(off).or_insert(0.0) += masu;
            }
            if more != 0.0 && !gone {
                *kerns.entry(off).or_insert(0.0) += more;
            }
            let okuri = |c: char| okuri(c, masu) + kern + more;
            // **A slash follows the Unicode line breaking rules** (UAX #14),
            // not Word. It stays with the word before it, since LB13 allows
            // no break before it, and a line may break after it:
            // "licenses/" | "permits". Word keeps "licenses/permits" whole,
            // and this engine does not copy that (decided 2026-09-23).
            // Between digits ("1/2", "2026/09/23") there is no break after
            // it either (LB25), and "//" stays together (LB13 again)
            if ch == '/' && !word.is_empty() {
                for c in ue {
                    word.push((c, okuri(c), off));
                }
                if !gone { off += moto.len_utf8(); }
                let kazu = word.iter().all(|(c, ..)| c.is_ascii_digit() || matches!(c, '/' | '.' | ','));
                let tsuzuku = match moji_it.peek() {
                    Some('/') => true,
                    Some(n) => kazu && n.is_ascii_digit(),
                    None => false,
                };
                if !tsuzuku {
                    out.push(Tok::Word(std::mem::take(&mut word), rpt, run.fmt.clone(), run.font.clone()));
                }
                continue;
            }
            if is_word_char(ch) || (!word.is_empty() && word_ni_tsuku(ch)) {
                for c in ue {
                    word.push((c, okuri(c), off));
                }
                if !gone { off += moto.len_utf8(); }
                continue;
            }
            if !word.is_empty() {
                out.push(Tok::Word(std::mem::take(&mut word), rpt, run.fmt.clone(),
                                   run.font.clone()));
            }
            if ch == ' ' || ch == '\u{3000}' {
                out.push(Tok::Space(ch, okuri(ch), rpt,
                                    run.fmt.clone(), run.font.clone(), off));
            } else {
                out.push(Tok::One(ch, okuri(ch), rpt,
                                  run.fmt.clone(), run.font.clone(), off));
            }
            if !gone { off += moto.len_utf8(); }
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
/// one wins. `kasanaru` is true for the overlapping case.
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
pub(super) fn space_between_mm(zen_ato: f32, mae: f32, kasanaru: bool) -> f32 {
    if kasanaru { (mae - zen_ato).max(0.0) } else { mae }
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
    (tw / 20.0) * 25.4 / 72.0 + atama_no_gazou_mm(para) - list_hang_mm(para, pt * 25.4 / 72.0)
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
pub(super) fn atama_no_gazou_takasa(para: &Paragraph) -> f32 {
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
fn oku_gazou(sheet: &mut Sheet, im: &InlineImage, rect: [f32; 4]) {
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
        oku_gazou(sheet, &cut, [x, top, shown, h]);
    } else {
        oku_gazou(sheet, im, rect);
    }
}

/// Whether a picture stands in the middle of the text: it has a place after
/// the first character of the paragraph (the head ones are laid by
/// [`atama_no_gazou_mm`], the floating ones by the paper side). Word draws an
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
            oku_gazou(sheet, im, [x, y + im.valign.top_mm(im.h_mm, asc, desc), im.w_mm, im.h_mm]);
            x += im.w_mm;
            done[b] = true;
        }
    }
}

pub(super) fn atama_no_gazou_mm(para: &Paragraph) -> f32 {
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
    let jibun = para.left_twips != 0 || para.first_line_twips != 0 || para.first_line_chars.is_some();
    if para.list != ListKind::None && !jibun && !docx_item(para) { em * 2.0 } else { 0.0 }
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

pub(super) fn break_para(para: &Paragraph, m: &Metrics, measure: f32, marker: Option<&str>,
              hyphenate: bool, notes: &mut NoteCount, base: f32, tsume: bool, moji: f32,
              wrap_trail: bool, kin: &KinsokuRules) -> Vec<Vec<Cell>> {
    break_para_with(para, m, measure, marker, hyphenate, notes, base, tsume, moji, wrap_trail, kin, None, None)
}

/// [`break_para`] with the first `narrow.0` lines `narrow.1` mm shorter: the room a drop cap
/// takes beside them. With a `plan` each line has the width of its stretch beside the floating
/// drawings ([`crate::wrap::WrapPlan`]) and a stretch that a word does not fit in is refused
#[allow(clippy::too_many_arguments)]
pub(super) fn break_para_with(para: &Paragraph, m: &Metrics, measure: f32, marker: Option<&str>,
              hyphenate: bool, notes: &mut NoteCount, base: f32, tsume: bool, moji: f32,
              wrap_trail: bool, kin: &KinsokuRules, narrow: Option<(usize, f32)>,
              mut plan: Option<&mut crate::wrap::WrapPlan>) -> Vec<Vec<Cell>> {
    // **見出しは大きく太く組む**([`head_scale`])。大きさは「基準」を
    // 持ち上げる形にするので、run が自分で大きさを言っていればそちらが勝つ
    // (docx の作法どおり — run の指定はスタイルより強い)
    let scale = para_scale(para);
    let base = base * scale;
    let mut done: Vec<Vec<Cell>> = Vec::new();
    let mut cur: Vec<Cell> = Vec::new();
    let mut w_cur = 0.0f32;

    // Close the line, take back what the line start/end rules ask for, and
    // return the head of the next line (the carry)
    //
    // `kinsoku` is `w:kinsoku` (ECMA-376 17.3.1.16): when the paragraph turns
    // the rules off, no character is taken over to keep one from the start or
    // the end of a line
    fn close(done: &mut Vec<Vec<Cell>>, cur: &mut Vec<Cell>, w_cur: &mut f32,
             incoming_head: Option<char>, kinsoku: bool, kin: &KinsokuRules) -> Vec<Cell> {
        let mut carry: Vec<Cell> = Vec::new();
        // 1) Where the Unicode line breaking rules allow no break (ODF text
        //    only, `KinsokuRules::uax14`; it holds when the paragraph turns
        //    the list rules off, as `style:line-break="normal"` does), take
        //    the last character over to the next line. LibreOffice finds this
        //    break first and moves it back by the lists afterwards, without
        //    looking at these rules again (a space that the lists leave at the
        //    head of a line is the proof; checked 2026-11-03)
        // (A line without any such place ends at its last space: "x /usr" + "/bin", where UAX #14
        // keeps the space with the slash)
        if let Some(k) = cur.iter().rposition(|c| c.ch == ' ').filter(|_| kin.uax14 && !has_break(cur, incoming_head, kinsoku, kin)) {
            carry = cur.split_off(k + 1);
            done.push(std::mem::take(cur));
            *w_cur = carry.iter().map(|c| c.w_mm).sum();
            return carry;
        }
        let word = incoming_head.map_or(0, |h| kin.slash_word(|k| cur[k].ch, cur.len(), h));
        if word > 0 && word < cur.len() {
            carry = cur.split_off(cur.len() - word);
            if cur.last().is_some_and(|c| c.ch == ' ') {
                done.push(std::mem::take(cur));
                *w_cur = carry.iter().map(|c| c.w_mm).sum();
                return carry;
            }
        }
        while kin.uax14 && cur.len() > 1 {
            let head = carry.first().map(|c| c.ch).or(incoming_head);
            let Some(head) = head else { break };
            if !kin.uax14_joins_at(|k| cur[k].ch, cur.len(), head) {
                break;
            }
            carry.insert(0, cur.pop().unwrap());
        }
        // 2) The character that causes the break may not begin a line: take
        //    characters back until the new line's head is allowed to begin one
        let head = carry.first().map(|c| c.ch).or(incoming_head);
        if kinsoku && head.is_some_and(|c| kin.bars_start(c)) {
            while cur.len() > 1 {
                let c = cur.pop().unwrap();
                let head_ok = !kin.bars_start(c.ch);
                carry.insert(0, c);
                if head_ok {
                    break;
                }
            }
        }
        // 3) Leave no character that may not end a line (an opening bracket)
        //    at the end
        while kinsoku && cur.len() > 1 && cur.last().is_some_and(|c| kin.bars_end(c.ch)) {
            let c = cur.pop().unwrap();
            carry.insert(0, c);
        }
        done.push(std::mem::take(cur));
        *w_cur = carry.iter().map(|c| c.w_mm).sum();
        carry
    }

    // Whether the line may end somewhere before `head`
    fn has_break(cur: &[Cell], head: Option<char>, kinsoku: bool, kin: &KinsokuRules) -> bool {
        if kinsoku && cur.iter().all(|c| kin.bars_end(c.ch)) {
            return false;
        }
        if !kin.uax14 {
            return true;
        }
        (1..=cur.len()).any(|i| {
            let next = cur.get(i).map(|c| c.ch).or(head);
            next.is_none_or(|n| !kin.uax14_joins_at(|k| cur[k].ch, i, n))
        })
    }

    // **1行目の字下げ**(日本語の本文の作法)。1行目だけ行長を縮めます。
    // x をずらすのは呼ぶ側です([`first_line_mm`] を足す)。
    //
    // 空白の桝を1つ置く形も試しましたが、**画面の幅と合いません** — 桝の幅は
    // こちらが決めても、画面は空白の字をフォントの幅で描くからです
    // (2026-08-18 に実機で見て気づきました)。
    // ぶら下げ(負の値)はまだ組めないので、0 として扱います
    let first_mm = first_line_mm(para, base);
    // The rules for characters that may not begin or end a line, and the
    // punctuation that may stand beyond the end of a line, as the paragraph
    // (its style, the document default) states them: both are on unless
    // turned off (`w:kinsoku` 17.3.1.16, `w:overflowPunct` 17.3.1.21)
    let kinsoku = para.flags.kinsoku_on();
    let overflow = para.flags.overflow_on();

    // 箇条書きの印は本文の前に置く。**本文の一部にはしない**ので、
    // 編集中の文字位置とずれない(印は組版のときだけ現れる)
    if let Some(mk) = marker {
        let mk = mark_cells(para, m, mk, base);
        // **A mark aligned right ends where the others begin** (`w:lvlJc`, ECMA-376 17.9.7; "III."
        // of a table of contents stands left of "I."), one aligned at the center stands round that
        // place. A tab that goes back takes it there
        let (size, fmt, font) = mk.first().map_or((base, CharFormat::default(), None), |c| (c.size_pt, c.fmt.clone(), c.font.clone()));
        let before = mk.iter().map(|c| c.w_mm).sum::<f32>() * para.list_jc;
        if before > 0.0 {
            cur.push(Cell { ch: '\t', x_mm: 0.0, w_mm: -before, size_pt: size, fmt: CharFormat::default(),
                            font: font.clone(), off: 0, kern_mm: 0.0 });
            w_cur -= before;
        }
        for c in mk {
            w_cur += c.w_mm;
            cur.push(c);
        }
        // **印の後の本文は、左のインデントの位置から始めます**(2026-09-11)。
        // Word は番号の後にタブを置き、ぶら下げの幅まで送ります。
        //
        // **The gap is a tab, and it goes in as one.** `w:suff` is left out
        // of most levels, and its default is `tab` (ECMA-376 17.9.28), so the
        // text carries on at the level's tab stop, which sits where
        // `w:ind w:left` does. Widening the last mark cell instead put the
        // width in the model and nowhere else: the writers join cells that
        // touch into one string and let the face advance it, so the extra
        // width was dropped and Word's booklet template drew its bullet text
        // 9.43pt to the left of Word's (2026-09-21). A tab cell breaks that
        // run, and both writers already give it width without a glyph.
        // An odt list in the old mode gives a least space after the mark too: the text starts
        // at the larger of the hanging indent and the mark's width plus that space
        let hang = (-first_mm).max(if para.list_gap_pt > 0.0 { w_cur + para.list_gap_pt * PT_TO_MM } else { 0.0 });
        let tabbed = tab_after_mark(para, hang);
        if tabbed && w_cur < hang {
            cur.push(Cell { kern_mm: 0.0, ch: '\t', x_mm: 0.0, w_mm: hang - w_cur, size_pt: size,
                            fmt: fmt.clone(), font: font.clone(), off: 0 });
            w_cur = hang;
        } else if tabbed && para.list_gap_pt <= 0.0 {
            // A mark wider than the hanging indent (a level of "1.1.1." in a narrow hang): the tab
            // after it goes on to the next tab stop of the paragraph, or the next default one, as
            // Word's does (17.9.28, 17.15.1.25)
            let em = base * PT_TO_MM;
            let start = left_mm(para, em) + first_mm;
            let step = kin.tab_step() as f32 / 20.0 * PT_TO_MM;
            let stop = ((start + w_cur) / step).floor() * step + step;
            let own = para.tab_stops.iter().map(|t| t.twips as f32 / 20.0 * PT_TO_MM).filter(|t| *t > start + w_cur + 0.02);
            let stop = own.min_by(f32::total_cmp).unwrap_or(stop);
            // (at least a thin space: a mark that ends just short of a stop must not touch the text)
            let gap = (stop - start - w_cur).max(1.0);
            cur.push(Cell { kern_mm: 0.0, ch: '\t', x_mm: 0.0, w_mm: gap, size_pt: size,
                            fmt: fmt.clone(), font: font.clone(), off: 0 });
            w_cur += gap;
        }
    }
    // **タブは決まった位置まで送ります**(2026-09-01)。
    //
    // 前は1文字ぶんの幅しか送らず、字形も持っていないので豆腐が出ていました。
    // 内閣府の調査票の氏名欄は、下線が 78.6pt ぶん縮んでいました。
    // 止まる位置は段落の `w:tabs`、どれも越えていれば既定の刻みです。
    //
    // `w:pos` counts from the page text margin, not from the paragraph's
    // own left edge (ECMA-376 17.3.1.38), so the left indent comes off it.
    // Word's ATS resume puts the Skills columns at `w:pos="3874"` on a
    // paragraph indented `w:left="994"`, and we placed them 49.7pt too far
    // right (2026-09-21)
    let hidari_tw = left_mm(para, base * 25.4 / 72.0) * 72.0 * 20.0 / 25.4;
    // The next stop after `ima_mm`, and what it does to the text after it
    let tab_saki = |ima_mm: f32| -> (f32, crate::TabKind, Option<char>) {
        let ima_tw = ima_mm * 72.0 * 20.0 / 25.4 + hidari_tw;
        let tugi = para
            .tab_stops
            .iter()
            .copied()
            .filter(|t| t.twips as f32 > ima_tw + 0.5)
            .min_by(|a, b| a.twips.cmp(&b.twips))
            .map(|t| (t.twips as f32, t.kind, t.leader))
            .unwrap_or_else(|| {
                let k = kin.tab_step() as f32;
                (((ima_tw / k).floor() + 1.0) * k, crate::TabKind::Left, None)
            });
        (((tugi.0 - hidari_tw) / 20.0) * 25.4 / 72.0, tugi.1, tugi.2)
    };
    let (toks, kerns, auto_gaps) = tokenize_odf(para, m, notes, base, moji, kin.uax14);
    let kern_at = |o: usize| kerns.get(&o).copied().unwrap_or(0.0);
    // The space between East Asian text and Latin letters of an ODF paragraph is
    // not counted at the end of a line (LibreOffice breaks the line between the
    // two characters and the space stays out), so a character fits there
    // without it
    // The letter spacing (`fo:letter-spacing`) of the last character of a line is not counted
    // either: with 12pt characters and 1pt spacing, LibreOffice sets 10 on a line 129.5pt wide,
    // where 10 advances are 130pt (checked in its PDFs, 2026-11-06)
    let spacing_gap = |f: &CharFormat| -> f32 { if kin.uax14 { (f.spacing_pt * PT_TO_MM).max(0.0) } else { 0.0 } };
    let tail_gap = |t: &Tok| -> f32 {
        match t {
            Tok::One(_, _, _, f, _, o) | Tok::Space(_, _, _, f, _, o) => auto_gaps.get(o).copied().unwrap_or(0.0) + spacing_gap(f),
            Tok::Word(cs, _, f, _) => cs.last().and_then(|c| auto_gaps.get(&c.2)).copied().unwrap_or(0.0) + spacing_gap(f),
        }
    };
    // **On the character grid of an odt the letter spacing of East Asian text does not count for
    // the end of the line**: LibreOffice finds the place to break as if there were none, in the
    // stretch it is breaking, and draws the letters with it. A line with closed-up letters ends
    // early, one with opened letters runs over the margin (MEASURED on 26.8.3.1, 2026-12-26, with
    // six spacings from -3 to 3pt; what stands on the line before the stretch counts as drawn)
    let on_grid = moji != 0.0 && crate::font::odf_lines() && para.snaps_to_grid();
    let uncounted = |line: &[Cell], t: &Tok| -> f32 {
        let (Tok::One(_, _, _, f, _, o) | Tok::Space(_, _, _, f, _, o)) = t else { return 0.0 };
        if !on_grid || f.spacing_pt == 0.0 || !kerns.contains_key(o) {
            return 0.0;
        }
        let one = f.spacing_pt * PT_TO_MM;
        let same = line.iter().rev().take_while(|c| c.fmt == *f && kerns.contains_key(&c.off)).count();
        // (`tail_gap` has the space after this letter already when it opens the text)
        one * (same as f32 + if one < 0.0 { 1.0 } else { 0.0 })
    };
    // **The width of the text a tab carries to its stop.** A centre or a
    // right stop needs to know how wide the run after the tab is, up to the
    // next tab or the end of the line (ECMA-376 17.3.1.37), so the tokens
    // are measured ahead. Word's business plan template 8989d4b5 sends its
    // page number to a right stop at 9360 twips, and we left it right after
    // the company name (2026-09-21)
    let saki_haba = |from: usize| -> f32 {
        let mut w = 0.0f32;
        for t in toks[from..].iter() {
            match t {
                Tok::One('\t', ..) | Tok::Space('\t', ..) => break,
                Tok::One('\n', ..) | Tok::Space('\n', ..) => break,
                Tok::One(_, x, ..) | Tok::Space(_, x, ..) => w += *x,
                Tok::Word(cs, ..) => w += cs.iter().map(|(_, x, _)| *x).sum::<f32>(),
            }
        }
        w
    };
    // The spaces of a justified line of an odt may shrink ([`odf_give`])
    let shrinks = para.align == Align::Justify && crate::font::odf_shrinks() && !on_char_grid(para, moji);
    // The room of the line of that number
    let line_width = |n: usize, plan: Option<&mut crate::wrap::WrapPlan>| -> f32 {
        let (line, first) = match plan {
            Some(p) => (p.width(n), p.first_indent(0, first_mm)),
            None => match narrow {
                Some((k, w)) if n < k => ((measure - w).max(1.0), first_mm),
                _ => (measure, first_mm),
            },
        };
        if n == 0 { (line - first).max(1.0) } else { line }
    };
    // A tab stop between the right indent and the margin is used, and the text after the tab may
    // stand there: a table of contents keeps its entries short with a right indent and puts the
    // page numbers at the margin. This is the number of the line with such a tab
    let mut past_indent: Option<usize> = None;
    let indent_mm = (para.right_twips.max(0) as f32) / 20.0 * PT_TO_MM;
    let tab_over = crate::font::odf_tab_over_mm();
    for ti in 0..toks.len() {
        // タブの幅は、いまの位置から次の止まる所までです
        let okikae;
        let tok: &Tok = match &toks[ti] {
            Tok::One('\t', _, s, f, ft, o) => {
                let ima = w_cur + if done.is_empty() { first_mm } else { 0.0 };
                let (saki, kind, hiku) = tab_saki(ima);
                // **A stop past the end of the line stands at the end of
                // the line.** The `TOC1` style of Word's business plan
                // template 8989d4b5 puts its last stop at 10790 twips on a
                // 9360 twip line, and Word ends those entries at the right
                // margin (2026-09-21)
                let stop = saki.min(measure + indent_mm + if kind == crate::TabKind::Left { 0.0 } else { tab_over });
                if stop > measure + FIT_EPS_MM && kind != crate::TabKind::Left {
                    past_indent = Some(done.len());
                }
                let saki = if past_indent == Some(done.len()) { stop } else { saki.min(measure) };
                let ato = match kind {
                    crate::TabKind::Center => saki_haba(ti + 1) / 2.0,
                    crate::TabKind::Right => saki_haba(ti + 1),
                    _ => 0.0,
                };
                let haba = (saki - ato - ima).max(0.0);
                // **The leader fills the gap** (`w:leader`, ECMA-376
                // 17.3.1.37): a table of contents draws its dotted line
                // this way. The dots are not body text, so they carry the
                // tab's own byte position, like a list mark
                match hiku.filter(|_| haba > 0.0) {
                    Some(ch) => {
                        let hen = m.advance_for(ft.as_deref(), ch, *s).max(0.01);
                        let kazu = (haba / hen).floor().max(0.0) as usize;
                        let amari = haba - hen * kazu as f32;
                        let mut cs: Vec<(char, f32, usize)> = Vec::with_capacity(kazu + 1);
                        if amari > 0.01 {
                            cs.push(('\t', amari, *o));
                        }
                        cs.extend((0..kazu).map(|_| (ch, hen, *o)));
                        okikae = Tok::Word(cs, *s, f.clone(), ft.clone());
                    }
                    None => okikae = Tok::Space('\t', haba, *s, f.clone(), ft.clone(), *o),
                }
                &okikae
            }
            t => t,
        };
        let (cells, w): (Vec<Cell>, f32) = match &tok {
            Tok::One(ch, w, s, f, ft, o) =>
                (vec![Cell { ch: *ch, x_mm: 0.0, w_mm: *w, size_pt: *s, fmt: f.clone(),
                             font: ft.clone(), off: *o, kern_mm: kern_at(*o) }], *w),
            Tok::Word(cs, s, f, ft) => (
                cs.iter().map(|(c, w, o)| Cell { ch: *c, x_mm: 0.0, w_mm: *w, size_pt: *s,
                                                 fmt: f.clone(), font: ft.clone(), off: *o,
                                                 kern_mm: kern_at(*o) })
                    .collect(),
                cs.iter().map(|(_, w, _)| *w).sum()),
            Tok::Space(ch, w, s, f, ft, o) =>
                (vec![Cell { ch: *ch, x_mm: 0.0, w_mm: *w, size_pt: *s, fmt: f.clone(),
                             font: ft.clone(), off: *o, kern_mm: kern_at(*o) }], *w),
        };

        // 1行目だけ行長が短い(字下げのぶん)
        // **段落の中の改行(docx の `w:br`、AsciiDoc の行末の ` +`)は、ここで
        // 行を切ります**(2026-09-08)。前は空白と同じ扱いで、画面は次の行に
        // 見えて紙では1行に繋がっていました。字は幅 0 で行末に残します —
        // 打鍵の位置(off)が字と対応しているためです
        if matches!(&tok, Tok::Space('\n', ..) | Tok::One('\n', ..)) {
            let mut nl = cells;
            for c in &mut nl {
                c.w_mm = 0.0;
            }
            cur.extend(nl);
            done.push(std::mem::take(&mut cur));
            w_cur = 0.0;
            // **A picture right after the break stands at the start of the next
            // line** (LibreOffice and Word do the same). Its width is a cell
            // of its own that draws nothing (a line break character, which
            // the writers skip), so the line breaks with it and the text
            // after it starts after the picture
            if let Tok::One(_, _, s, f, ft, o) | Tok::Space(_, _, s, f, ft, o) = tok {
                let lead: f32 = para.images.iter().chain(para.images_new.iter())
                    .filter(|im| is_mid_image(para, im) && im.off == *o + 1)
                    .map(|im| im.w_mm)
                    .sum();
                if lead > 0.0 && ti + 1 < toks.len() {
                    cur.push(Cell { ch: '\n', x_mm: 0.0, w_mm: lead, size_pt: *s, fmt: f.clone(),
                                    font: ft.clone(), off: *o + 1, kern_mm: 0.0 });
                    w_cur = lead;
                }
            }
            continue;
        }
        let measure = loop {
            let line = line_width(done.len(), plan.as_deref_mut());
            // A word that does not fit the stretch beside a floating drawing is not put into
            // it: the line takes the next stretch or moves below the drawing
            if let Some(p) = plan.as_deref_mut() {
                if cur.is_empty() && !matches!(&tok, Tok::Space(..)) && w > line + FIT_EPS_MM && p.can_reject(done.len()) {
                    p.reject(done.len());
                    continue;
                }
            }
            break if past_indent == Some(done.len()) { line + indent_mm + tab_over } else { line };
        };
        // **A character that may not begin a line stays at the end of the
        // line, past the measure** (hanging punctuation, "oikomi").
        //
        // Punctuation and closing brackets cannot begin a line. Pushing the
        // character before them to the next line (oidashi) made a line hold
        // one or two characters fewer than the original: the Cabinet Office
        // survey form lets a closing 」 stand a full character past the
        // right margin. Only one character hangs; if several followed, the
        // line would keep growing.
        //
        // Which characters those are is `KinsokuRules` (ECMA-376 17.3.1.16):
        // small kana and the long vowel mark are not among them by default
        let oikomi = overflow
            && matches!(&tok, Tok::One(ch, ..) if kin.hangs(*ch))
            && !cur.is_empty()
            // docx: not after a character that may not begin a line itself.
            // With a list of hanging characters (ODF), one character hangs
            // after anything that fits, so 、 hangs after ）, as in
            // LibreOffice's PDF; once the line is over the measure, none
            && if kin.hanging.is_some() {
                w_cur - uncounted(&cur, tok).max(0.0) <= measure + FIT_EPS_MM
            } else {
                !cur.last().is_some_and(|c: &Cell| kin.bars_start(c.ch))
            };
        // **句読点の詰め**(Word の compressPunctuation。2026-09-09)。行の約物の
        // 空きを詰めれば入る字は、行に留めます([`tsume_yoyuu`])
        let yoyuu = if tsume { tsume_goukei(&cur) + tsume_goukei(&cells) } else { 0.0 };
        // **A hair of room, 0.003mm**: a right tab that is clamped to the end
        // of the line is laid to end exactly there, and float rounding put
        // the page number of a table of contents entry over the end
        // (2026-10-17)
        let give = if shrinks { odf_give(&cur, tok) } else { 0.0 };
        let broke = w_cur + w - give - yoyuu - tail_gap(tok) - uncounted(&cur, tok) > measure + FIT_EPS_MM && !cur.is_empty() && !oikomi;
        if broke {
            if let Tok::Space(..) = tok {
                // **行末の空白は折らず、右の余白へぶら下げます**(2026-09-09、Word の
                // PDF で測った)。半角も全角も同じで、幅の上限は無い。裁判所の訴状の
                // 「住所（送達場所）＋全角空白 32 字」は 40 字目を余白に置き、厚労省の
                // 届は全角空白 38 字を紙の端を 43pt 越えて置いていた。docx の設定
                // `w:wrapTrailSpaces`(`Document::wrap_trail_spaces`)が立っている
                // 文書だけ、余白の所で折る
                if !wrap_trail {
                    w_cur += w;
                    cur.extend(cells);
                    continue;
                }
                cur = close(&mut done, &mut cur, &mut w_cur, None, kinsoku, kin);
                continue;
            }
            // 欧文の語は、設定が入っていれば音節で折って - を付ける
            if hyphenate {
                if let Tok::Word(cs, sz, f, ft) = &tok {
                    if let Some(k) = hyphen_split(cs, *sz, m, ft.as_deref(), measure - w_cur) {
                        for (c, wch, o) in &cs[..k] {
                            cur.push(Cell { ch: *c, x_mm: 0.0, w_mm: *wch,
                                size_pt: *sz, fmt: f.clone(), font: ft.clone(), off: *o,
                                kern_mm: kern_at(*o) });
                            w_cur += *wch;
                        }
                        // ハイフンは本文の字ではない。バイト位置は直前の字に重ねる
                        // (欧文の字は1バイトなので、行末の勘定が壊れない)
                        let hw = m.advance_for(ft.as_deref(), '-', *sz);
                        let off_h = cs[k - 1].2;
                        cur.push(Cell { ch: '-', x_mm: 0.0, w_mm: hw,
                            size_pt: *sz, fmt: f.clone(), font: ft.clone(), off: off_h, kern_mm: 0.0 });
                        w_cur += hw;
                        cur = close(&mut done, &mut cur, &mut w_cur, None, kinsoku, kin);
                        for (c, wch, o) in &cs[k..] {
                            cur.push(Cell { ch: *c, x_mm: 0.0, w_mm: *wch,
                                size_pt: *sz, fmt: f.clone(), font: ft.clone(), off: *o,
                                kern_mm: kern_at(*o) });
                            w_cur += *wch;
                        }
                        continue;
                    }
                }
            }
            let head = cells.first().map(|c| c.ch);
            // **Where a blank is what no longer fits, an odt breaks after the blanks**, whatever
            // follows them: 「理由：」 and 18 wide blanks past the end of the line are followed by a
            // line with the closing bracket alone (sw/source/core/text/guess.cxx looks at the
            // character at the cut first; LibreOffice 26.8.3.1, 2026-12-26)
            let blanks = cur.iter().rev().take_while(|c| matches!(c.ch, ' ' | '\u{3000}')).count();
            let after_blanks = kin.uax14 && blanks > 0 && blanks < cur.len() && w_cur > measure + FIT_EPS_MM;
            // **One letter of the next word stays on the line in Western text whose language is
            // Japanese**, where one fits and two do not ("Aliquam n" + "on varius"). MEASURED on
            // LibreOffice 26.8.3.1 (2026-12-26) with 31 texts in 50 widths: with two letters that
            // fit the word goes on whole; the sign before the word counts as its first letter
            // ('"' + 'quam"') unless it may not end a line; in English no word is cut
            if kin.uax14 && plan.is_none() && !after_blanks {
                let ja = |c: &Cell| {
                    c.fmt.lang.as_deref().is_some_and(|l| l.split('-').next() == Some("ja"))
                        && !c.fmt.itta.asian
                        && !c.ch.is_whitespace()
                        && crate::font::odf_script(c.ch) != Some(true)
                };
                let may_end = |line: &[Cell], next: char| {
                    let i = line.len();
                    i > 0 && !kin.uax14_joins_at(|k| line[k].ch, i, next) && !(kinsoku && (kin.bars_start(next) || kin.bars_end(line[i - 1].ch)))
                };
                let one = match &cells[..] {
                    [a, b, ..] if ja(a) && ja(b) && w_cur + a.w_mm <= measure + FIT_EPS_MM => {
                        let mut w = w_cur;
                        let fits = |c: &&Cell| {
                            w += c.w_mm;
                            w <= measure + FIT_EPS_MM
                        };
                        let mut at = cells.iter().take_while(fits).count();
                        // (a sign that may not begin a line takes the letter before it along first)
                        while kinsoku && at > 1 && at < cells.len() && (kin.bars_start(cells[at].ch) || kin.bars_end(cells[at - 1].ch)) {
                            at -= 1;
                        }
                        (at == 1 && may_end(&cur, a.ch)).then_some(1)
                    }
                    [a, ..] if ja(a) && w_cur + a.w_mm > measure + FIT_EPS_MM => {
                        let last = cur.len() - 1;
                        let c = &cur[last];
                        (ja(c) && !(kinsoku && (kin.bars_end(c.ch) || kin.bars_start(a.ch)))
                            && kin.uax14_joins_at(|k| cur[k].ch, cur.len(), a.ch)
                            && may_end(&cur[..last], c.ch)).then_some(0)
                    }
                    _ => None,
                };
                if let Some(n) = one {
                    let mut rest = cells;
                    cur.extend(rest.drain(..n));
                    done.push(std::mem::take(&mut cur));
                    w_cur = rest.iter().map(|c| c.w_mm).sum();
                    cur = rest;
                    continue;
                }
            }
            if after_blanks {
                done.push(std::mem::take(&mut cur));
                w_cur = 0.0;
            } else if has_break(&cur, head, kinsoku, kin) || kin.uax14 && cur.iter().any(|c| c.ch == ' ') {
                cur = close(&mut done, &mut cur, &mut w_cur, head, kinsoku, kin);
            } else if !matches!(&toks[ti], Tok::Word(..)) {
                // No place to break in the whole line: it ends where it is full
                done.push(std::mem::take(&mut cur));
                w_cur = 0.0;
            }
            // The word starts a new line: it may not fit the stretch of that line either
            if let Some(p) = plan.as_deref_mut() {
                if cur.is_empty() && !matches!(&tok, Tok::Space(..)) {
                    while w > p.width(done.len()) + FIT_EPS_MM && p.can_reject(done.len()) {
                        p.reject(done.len());
                    }
                }
            }
        }
        // **折り返した行の頭の空白は組みません。** 語と語の区切りが
        // 行頭に来ただけなので、字下げではありません。
        //
        // ただし**段落の1行目は別**です(2026-08-30)。日本の書類は
        // `w:ind` を使わず全角スペースで字下げすることが多く、内閣府の
        // 告知書では「　あなたは、」の1字と「　　…　様」の9字がそれです。
        // 落とすと字下げが消えて、宛名が余白に貼り付きます
        // 全角の空白は字なので、折り返した行の頭でも落とさない(Word は
        // 空白だけの行を作る)
        // (After a line break in the paragraph the spaces were typed there: they stay, as in
        // Word and in LibreOffice 26.8, 2026-12-26)
        let after_break = done.last().and_then(|l| l.last()).is_some_and(|c| c.ch == '\n');
        if cur.is_empty() && !done.is_empty() && !after_break {
            if let Tok::Space(' ', ..) = tok {
                continue;
            }
        }
        // **A word longer than a line** (a long address, a row of letters without a space) goes
        // on to the next line where the line is full, as in Word and LibreOffice. It ran on
        // past the paper (2026-12-26)
        if matches!(&toks[ti], Tok::Word(..)) && (broke || cur.is_empty()) {
            let room = line_width(done.len(), plan.as_deref_mut());
            if w_cur + w - tail_gap(tok) > room + FIT_EPS_MM {
                for c in cells {
                    if !cur.is_empty() && w_cur + c.w_mm > line_width(done.len(), plan.as_deref_mut()) + FIT_EPS_MM {
                        done.push(std::mem::take(&mut cur));
                        w_cur = 0.0;
                    }
                    w_cur += c.w_mm;
                    cur.push(c);
                }
                continue;
            }
        }
        w_cur += w;
        cur.extend(cells);
    }
    // **A break at the end of the paragraph is followed by an empty line** (Word 16.0: a resume
    // template has the same 43.36pt from a line that ends with a break to the next heading as over
    // an empty paragraph; LibreOffice 26.8 does the same, 2026-12-26). A picture after the break
    // stands in that line and is placed by the caller
    let ends_in_break = done.last().and_then(|l| l.last()).is_some_and(|c| {
        c.ch == '\n' && !para.images.iter().chain(para.images_new.iter()).any(|im| im.off == c.off + 1)
    });
    if !cur.is_empty() || done.is_empty() || ends_in_break {
        done.push(cur);
    }
    // The space after the last character of a line is not part of the line
    if !auto_gaps.is_empty() {
        for line in &mut done {
            if let Some(c) = line.last_mut() {
                if let Some(g) = auto_gaps.get(&c.off) {
                    c.w_mm = (c.w_mm - g).max(0.0);
                    c.kern_mm = (c.kern_mm - g).max(0.0);
                }
            }
        }
    }
    // 太字は**紙面のセルにだけ**掛ける。模型の run は触らない —
    // 触ると開いて保存しただけで文書に `<w:b/>` が焼き付く。
    // `CharFormat.bold` は bool なので「未指定」と「明示的に太字でない」を
    // 区別できず、見出しの中で太字を外している run も太字になる。
    // **平らな見出しより害は小さい**と見て倒した(styles.xml を読むように
    // したら、そこで正しく解ける)
    if scale > 1.0 {
        for line in &mut done {
            for c in line {
                c.fmt.bold = true;
            }
        }
    }
    done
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
    if para.before_itta || para.style_id.is_some() {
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
    if para.after_itta || para.style_id.is_some() {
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
            let up = crate::font::agari_em(f.as_deref())? * pt;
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
    let sizen = syotai_lh_mm(para, base, font).unwrap_or(frame.line_height_mm * para_scale(para));
    let hako = match para.line_pt {
        Some(_) => lh,
        None => sizen.min(lh),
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
    let mut oki = match para.line_pt {
        Some((_, true)) => hako * 0.8,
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
        None => match crate::font::agari_em(font) {
            Some(em) => size_pt * em * para.spacing().min(1.0) * PT_TO_MM,
            None => hako - size_pt * 0.28 * PT_TO_MM,
        },
        _ => hako - size_pt * 0.28 * PT_TO_MM,
    };
    // **行グリッド**(2026-09-09)。倍率の段落は、グリッドに切り上げた1行の中に
    // 字を**まん中**に置く(LibreOffice の Word 互換の組み方と同じ。Word の PDF で
    // 測って直す予定)
    if odf_grid {
        // On the grid of an odt the letters stand in the middle of the line, also when its height
        // is given
        let line = if para.line_pt.is_some() { lh } else { odf_grid_start(sizen, pitch) };
        // (of a line with smaller letters than the others of the paragraph, their own height)
        let sizen = crate::font::okuri_em(font).map_or(sizen, |em| size_pt * em * PT_TO_MM);
        let up = crate::font::agari_em(font).map_or(sizen - size_pt * 0.28 * PT_TO_MM, |em| size_pt * em * PT_TO_MM);
        oki = up + (line - sizen) / 2.0;
    } else if pitch > 0.0 && para.snaps_to_grid() && para.line_pt.is_none() {
        oki += (grid_up(sizen, pitch) - sizen) / 2.0;
    }
    // **The mark is where the baseline is, not a floor for it.** `y_mm` is
    // the box top plus [`BASE_UP_MM`], a fixed 4mm, and the writers draw at
    // `y_mm + dip_mm`; clamping at 0 pinned every line whose baseline sits
    // less than 4mm below its box top — that is, anything under about 12pt
    // — to 11.34pt. The header of Word's business plan template 8989d4b5
    // is 7.92pt and Word draws it 7.5pt below the header distance, where we
    // drew it 11.3pt below (2026-09-21)
    oki - BASE_UP_MM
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
    ((mm - GRID_YURUSU_PT * PT_TO_MM) / p).ceil().max(1.0) * p
}

/// **The line of a paragraph that holds a drawing and nothing else** (picture, inline shape,
/// SmartArt): its height in mm and the distance from the line's top to the top of the drawing.
/// `h` is the height of the tallest drawing and `sizen` the natural height of a text line of the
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
pub(super) fn picture_line(para: &Paragraph, h: f32, sizen: f32, pitch_pt: f32) -> Option<(f32, f32)> {
    let n = h.max(sizen);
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
            let l = n + (para.spacing() - 1.0) * sizen;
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
    let mut aru = false;
    for l in sheet.lines.iter().filter(|l| l.y_mm >= last - 0.01 && l.y_mm < y - 0.01) {
        aru = true;
        if l.cells.iter().any(|c| !c.ch.is_whitespace()) {
            return;
        }
    }
    if !aru {
        return;
    }
    let ari = |ys: f32, h: f32| ys + h > last - 0.01 && ys < y - 0.01;
    if sheet.images.iter().any(|(_, b, _)| ari(b[1], b[3]))
        || sheet.inline_shapes.iter().any(|(_, b, _)| ari(b[1], b[3]))
        || sheet.float_images.iter().any(|f| ari(f.rect[1], f.rect[3]))
        || sheet.rules.iter().any(|r| ari(r.at[1].min(r.at[3]), (r.at[3] - r.at[1]).abs()))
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
    let natural = syotai_lh_mm(para, base, font).unwrap_or(frame.line_height_mm * para_scale(para));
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
        syotai_lh_mm(para, base, font).unwrap_or(frame.line_height_mm * para_scale(para))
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
const GRID_YURUSU_PT: f32 = 0.1;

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
    let sizen = match syotai_lh_mm(para, base, font) {
        Some(mm) => mm,
        None => frame.line_height_mm * para_scale(para),
    };
    let snap = pitch > 0.0 && para.snaps_to_grid();
    let kihon = if snap { grid_up(sizen, pitch) } else { sizen };
    match para.line_pt {
        // exact は書体を見ません。atLeast は下限です
        Some((pt, true)) => pt * PT_TO_MM,
        Some((pt, false)) if pt <= 0.0 => sizen,
        // **最小値(`atLeast`)の段落は行グリッドに合わせません**(2026-09-09、
        // Word の PDF で測った)。前は指定を満たした後さらにグリッドへ切り上げて
        // いたので、19.3pt のグリッドの表のセルで「最小 20.6pt」の空の段落が
        // 38.6pt になり、横浜市の道路廃止通知は行が倍の高さだった(Word の行は
        // 28pt = 20.6pt + 余白)
        Some((pt, false)) => sizen.max(pt * PT_TO_MM),
        // **倍率(1.5 行など)は升の倍率です**(2026-09-09、Word の PDF で測った)。
        // 字が升に収まる段落は 升 × 倍率(14.55pt の升で 1.5 行は 21.8pt)。字が升より
        // 高い段落は、切り上げた高さの方が大きければそちら(12pt の字が 14.55pt の
        // 升で 1.5 行なら 2 升 = 29.1pt。前は 2 升 × 1.5 = 43.7pt で、厚労省の届が
        // 1 頁に収まらなかった)
        None => {
            if snap && para.spacing() != 1.0 {
                (pitch * PT_TO_MM * para.spacing()).max(kihon)
            } else {
                kihon * para.spacing() + odf_blank_spacing_mm(para, base, font, sizen)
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
        r.fmt.bold && crate::font::vertical_okuri_em_of_run(r.font.as_deref().or(pfont), pfont).is_some()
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
/// ([`crate::font::vertical_okuri_em`]) has its own height there; everything else keeps the
/// height of a horizontal line.
fn lh_body(doc: &Document, para: &Paragraph, frame: &Frame, base: f32, font: Option<&str>, pitch: f32) -> f32 {
    // A column on the line grid keeps the pitch of the grid
    let on_grid = pitch > 0.0 && para.snaps_to_grid();
    if doc.vertical && para.line_pt.is_none() && !on_grid && !para.runs.is_empty() {
        let scale = para_scale(para);
        let mut tall: Option<f32> = None;
        for r in &para.runs {
            match crate::font::vertical_okuri_em_of_run(r.font.as_deref().or(font), font) {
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
/// `None` を返します。行送りの倍率は [`crate::font::okuri_em`] が引きます。
fn syotai_lh_mm(para: &Paragraph, base: f32, font: Option<&str>) -> Option<f32> {
    let base = base * para_scale(para);
    // A paragraph with no letters has the height of its mark. With letters the base size is not a
    // least height: it only stands for a run that states no size (a 10pt paragraph in a document
    // of 11pt has lines of 10pt)
    let blank = |r: &Run| crate::font::no_line_height(&r.text) && r.fmt.field.is_none() && r.fmt.footnote.is_none();
    let empty = para.runs.iter().all(blank);
    // (LibreOffice has a rounding of its own for the lines of an odt)
    let height = |name: Option<&str>, pt: f32| {
        crate::font::odf_line_pt(name, pt, empty).or_else(|| crate::font::okuri_em(name).map(|em| pt * em)).map(|pt| pt * PT_TO_MM)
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
    let mut takai = if para.runs.is_empty() { height(font, base) } else { None };
    for r in para.runs.iter().filter(|r| empty || !blank(r)) {
        // (The border round the text stands above and below it in an odt, [`border_room`])
        let border = if crate::font::odf_lines() { r.fmt.border().map_or(0.0, |b| 2.0 * (b.w_pt + b.pad_pt) * PT_TO_MM) } else { 0.0 };
        let mm = height(r.font.as_deref().or(font), r.pt(base))? + border;
        takai = Some(takai.map_or(mm, |t: f32| t.max(mm)));
    }
    for (face, pt) in para.runs.iter().flat_map(control_marks) {
        takai = height(face.as_deref().or(font), *pt).map(|mm| takai.map_or(mm, |t| t.max(mm))).or(takai);
    }
    takai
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

/// One run of [`layout`]. `hint` holds the floating drawings of an earlier run, `seen` collects
/// the ones of this run
/// A floating drawing that stands in the middle of its paragraph and counts its vertical
/// position from the line that holds it
fn is_late_anchor(para: &Paragraph, a: &str) -> bool {
    para.anchor_offs.get(a).is_some_and(|o| *o > 0) && crate::wrap::from_line(a)
}

/// For a drawing aligned on its line (docx): the y the paper side counts the line from, which is
/// where the line stood in the first run, before the text wrapped. The line's height goes to the
/// sheet; without the first run's numbers the caller's own y stands (None)
fn line_anchor_y(bi: usize, a: &str, hint: &crate::wrap::Hints, sheet: &mut Sheet, margin_top: f32, line_h: f32) -> Option<f32> {
    if !crate::wrap::aligned_on_line(a) {
        return None;
    }
    match hint.line_box.get(&(bi, a.to_string())) {
        Some(&(rel, h)) => {
            sheet.anchor_line_h.insert(a.to_string(), h);
            sheet.anchor_keep.remove(a);
            Some(margin_top + rel + BASE_UP_MM)
        }
        None => {
            sheet.anchor_line_h.insert(a.to_string(), line_h);
            None
        }
    }
}

fn layout_pass(doc: &Document, m: &Metrics, frame: &Frame, hint: &crate::wrap::Hints, seen: &mut crate::wrap::Hints, memo: Option<&mut crate::layout_memo::MemoRun>) -> Sheet {
    let _rules = crate::font::line_rules(doc);
    let mut sheet = Sheet::default();
    // The floating drawings text wraps around (see [`crate::wrap`])
    let mut floats: Vec<crate::wrap::Float> = Vec::new();
    let mut floats_from: Option<usize> = None;
    // The context to compute the floats of a drawing that counts from its own line (first run only)
    let box_sizes = crate::wrap::text_box_sizes(doc, m);
    let mut late_ctx: Option<crate::wrap::Ctx> = None;
    sheet.box_sizes = box_sizes.clone();
    sheet.covers = hint.covers.clone();
    sheet.odf_source = doc.odf_source;
    sheet.base_font = doc.font.clone();
    sheet.page_start = doc.page_start;
    let mut y = frame.y0_mm;
    // 無指定の run をどの大きさで組むか。文書ごとに1回だけ解く
    let base = doc.base_pt();
    // 節ごとの用紙。空なら節は1つで、行長は frame のものをそのまま使う
    // (今までの道を1ミリも変えないため — 節の無い文書が大多数)
    let sect_geo = section_geometry(doc);
    // 脚注の通し番号。**文書に出てくる順**に振る(表の中の印も同じ流れで数える)
    let mut note_no = NoteCount::of(doc);
    if let Some(first) = sect_geo.first() {
        // **0 から**置く。上の余白(y0_mm)から置くと、その手前を引いたときに
        // 「節が無い」と読めてしまい、**1ページ目だけ最後の節の紙**で刷られる
        // (2026-08-10、実物の2節 docx を PDF まで通して見つけた)
        sheet.sect_pages.push((0.0, *first));
        sheet.sect_hfs.push(section_hf_at(doc, 0));
        sheet.sect_hf_keys.push(section_hf_key_at(doc, 0));
        sheet.num_sects.push(NumSect {
            at: 0.0,
            start: section_hf_at(doc, 0).and_then(|h| h.page_start),
            fmt: first.page_fmt,
            new_page: true,
            page: *first,
        });
    }

    // 段落番号は「何番目の箇条書きか」で決まる。段落の位置ではない。
    // レベル(インデント)ごとに数え、浅い番号が進んだら深い数えは振り出しへ
    let mut counters: Vec<usize> = Vec::new();
    // The number each outline level has now (an odt's outline numbering of the headings)
    let mut outline_counts = [0u32; 10];
    // **普通の段落を挟んだ後の番号の続き具合。** docx の箇条書き(`list_id`
    // あり)は、同じ `numId` なら間に段落を挟んでも番号が続きます(Word の
    // 約束。手順書の「1. 2. 3.」の間の説明文)。AsciiDoc の箇条書き
    // (`list_id` なし)は今までどおり数え直します(2026-09-08、Word と
    // 並べて見つけた。1. 1. 1. と出ていた)
    let mut last_list_id: Option<u32> = None;
    // The counters of the docx lists that are not running now, per `w:num`
    let mut parked: std::collections::BTreeMap<u32, (Vec<usize>, Vec<ListKind>)> = Default::default();
    let mut list_interrupted = false;
    // 表の中の番号(numId ごとに文書全体で続く)
    let mut list_counts = CellCounts::default();
    // **段ごとの種類**(箇条書きか番号付きか)。種類が変われば別のリストなので
    // 番号は1から振り直す。前は種類を見ていなかったので、箇条書き2つの後の
    // 番号付きが「3.」から始まっていた(2026-08-18 に実機で見つけた)
    let mut kinds: Vec<ListKind> = Vec::new();
    // 本文(段落を \n で繋いだもの)における、いまの段落の頭のバイト位置
    let mut para_byte0 = 0usize;
    let mut table_no = 0usize;
    // 直前に浮かぶ表を組んだか(直後の空の段落は表の横に置かれるので場所を取らない)
    let mut ukabu = false;
    // Columns of different widths: the column the lines laid so far end in and the height of its
    // first line, counted the way `fold_columns_at` cuts them (see `column_floats`); the lines of
    // `uc_done` on are not counted yet, and the key tells that a page or section began
    let mut uc_state: Option<(usize, f32, f32)> = None;
    let mut uc_done = 0usize;
    let mut uc_key = (0usize, 0usize);
    let mut uc_breaks: Vec<usize> = Vec::new();
    // The lines (by number) that start a column earlier than its height asks, to leave no single
    // line of their paragraph behind (`w:widowControl`)
    let mut uc_cuts: Vec<usize> = Vec::new();
    // The space after the paragraph above (mm), kept so that the next
    // paragraph's space before overlaps it instead of adding to it
    // ([`space_between_mm`])
    let mut first_para_of_doc = true;
    let mut zen_ato = 0.0f32;
    // **横に字を流す浮かぶ表**の占める所(下端 y, 左 x, 右 x。mm)。この下端より上の
    // 段落は、表の横の幅で組む(Word の「文字列の折り返し」)
    let mut yoke: Option<(f32, f32, f32)> = None;
    // The band (top, bottom) a wide floating table takes on the page. Text
    // goes on above it and moves below it, not beside it
    let mut ukabu_obi: Option<(f32, f32)> = None;
    // **The title of a table is laid out as a paragraph above it** (`.題` before
    // `|===` or `table::`, kept in `Table::title`). The paragraph has the style of a
    // block title (`ブロックの題`) and stays with the table's first row. It shares the block
    // number of its table, adds nothing to the byte offsets and its lines are not body
    // lines, so the caret and the numbering of the blocks and cells do not move.
    // A floating table keeps no title above it (docx tables have none)
    let ghosts: Vec<Option<Block>> = doc.blocks.iter().map(|b| match b {
        Block::Table(t) if t.float_y_mm.is_none() => t.title.as_deref().filter(|s| !s.trim().is_empty()).map(|s| {
            match &t.title_para {
                Some(p) if p.runs.iter().map(|r| r.text.as_str()).collect::<String>() == s => Block::Para((**p).clone()),
                _ => Block::Para(Paragraph::for_table_title(s)),
            }
        }),
        _ => None,
    }).collect();
    let items: Vec<(usize, &Block)> = doc.blocks.iter().enumerate()
        .flat_map(|(bi, b)| ghosts[bi].iter().map(move |g| (bi, g)).chain(std::iter::once((bi, b))))
        .collect();
    // **Blocks that were laid out before are put in again** ([`crate::layout_memo`]). The
    // record of a block is taken when the next block starts, because the body of the loop
    // leaves with `continue` in many places
    struct Open {
        bi: usize,
        env: crate::layout_memo::Env,
        trivial: bool,
        marks: crate::layout_memo::Marks,
        y: f32,
        byte: usize,
    }
    let mut mm = memo;
    let mut open: Option<Open> = None;
    let mut skip_bi: Option<usize> = None;
    if let Some(mr) = mm.as_deref_mut() {
        mr.out = vec![None; doc.blocks.len()];
    }
    macro_rules! carry_now {
        () => {
            crate::layout_memo::Carry {
                counters: counters.clone(),
                outline_counts,
                last_list_id,
                parked: parked.clone(),
                list_interrupted,
                list_counts: list_counts.clone(),
                kinds: kinds.clone(),
                table_no,
                note_no,
                first_para_of_doc,
                zen_ato,
            }
        };
    }
    // A block set at the width of the column it falls in cannot be put in again at another y
    let uneven_any = sect_geo.iter().any(|g| g.uneven_columns()) || doc.page.is_some_and(|p| p.uneven_columns());
    macro_rules! trivial_now {
        () => {
            !uneven_any && !ukabu && yoke.is_none() && ukabu_obi.is_none() && floats.is_empty() && late_ctx.is_none()
        };
    }
    macro_rules! close_open {
        ($mr:expr) => {
            if let Some(o) = open.take() {
                let now = crate::layout_memo::Marks::of(&sheet);
                if o.trivial && trivial_now!() && o.marks.untouched(&now) {
                    $mr.out[o.bi] = Some(std::sync::Arc::new(crate::layout_memo::BlockRec {
                        env: o.env,
                        after: carry_now!(),
                        y_before: o.y,
                        dy: y - o.y,
                        byte_before: o.byte,
                        dbyte: para_byte0 - o.byte,
                        delta: crate::layout_memo::Delta::since(&sheet, &o.marks),
                    }));
                }
            }
        };
    }
    for (bi, block) in items {
        if skip_bi == Some(bi) {
            continue;
        }
        if let Some(mr) = mm.as_deref_mut() {
            if open.as_ref().map(|o| o.bi) != Some(bi) {
                close_open!(mr);
                let (lines_empty, brk_rel) = (sheet.lines.is_empty(), sheet.breaks.last().map(|b| y - b));
                let body_rel = sheet.lines.iter().rev().find(|l| l.from_body).map(|l| y - l.y_mm);
                let trivial = trivial_now!();
                let rec = mr
                    .reuse
                    .filter(|_| trivial)
                    .and_then(|r| r.old_index(bi).and_then(|o| r.memo.recs.get(o).cloned().flatten()));
                // The numbers carried in are compared where they stand: a block that is put in
                // again does not need a copy of them
                let same = |c: &crate::layout_memo::Carry| {
                    c.counters == counters
                        && c.outline_counts == outline_counts
                        && c.last_list_id == last_list_id
                        && c.parked == parked
                        && c.list_interrupted == list_interrupted
                        && c.list_counts == list_counts
                        && c.kinds == kinds
                        && c.table_no == table_no
                        && c.note_no == note_no
                        && c.first_para_of_doc == first_para_of_doc
                        && c.zen_ato == zen_ato
                };
                if let Some(rec) = rec.filter(|rec| same(&rec.env.carry) && rec.env.rest_same(lines_empty, brk_rel, body_rel)) {
                    rec.delta.apply(&mut sheet, y - rec.y_before, para_byte0 as isize - rec.byte_before as isize);
                    let c = &rec.after;
                    counters = c.counters.clone();
                    outline_counts = c.outline_counts;
                    last_list_id = c.last_list_id;
                    parked = c.parked.clone();
                    list_interrupted = c.list_interrupted;
                    list_counts = c.list_counts.clone();
                    kinds = c.kinds.clone();
                    table_no = c.table_no;
                    note_no = c.note_no;
                    first_para_of_doc = c.first_para_of_doc;
                    zen_ato = c.zen_ato;
                    y += rec.dy;
                    para_byte0 += rec.dbyte;
                    mr.out[bi] = Some(rec);
                    mr.replayed += 1;
                    skip_bi = Some(bi);
                    continue;
                }
                let env = crate::layout_memo::Env { carry: carry_now!(), lines_empty, brk_rel, body_rel };
                open = Some(Open { bi, env, trivial, marks: crate::layout_memo::Marks::of(&sheet), y, byte: para_byte0 });
            }
        }
        // この段落に効いている行長。節が変われば紙の幅も余白も変わるので、
        // **折り返しそのものがやり直しになる**(折る所だけの話ではない)
        // Columns of different widths: where the columns of the paragraph begin (the height the
        // columns are counted from), their height and their setup (ECMA-376 17.6.4)
        let mut uneven_cols: Option<(PageSetup, usize, f32, f32, f32)> = None;
        let block_measure = match sect_geo.get(bi).copied().or(doc.page.filter(|p| p.uneven_columns())) {
            // Columns of different widths: the paragraph starts at the width of the column its
            // first line falls in (the columns are counted from the last break of a page); the
            // lines after the end of a column are set again at the width of the next one
            Some(pg) if pg.uneven_columns() => {
                let span = (pg.h_mm - pg.bottom_mm - frame.y0_mm).max(10.0);
                let n = pg.cols();
                if let Block::Para(pp) = block {
                    if pp.column_break_before {
                        uc_breaks.push(para_byte0);
                    }
                }
                if uc_key != (sheet.breaks.len(), sheet.num_sects.len()) {
                    uc_key = (sheet.breaks.len(), sheet.num_sects.len());
                    uc_state = None;
                    uc_done = sheet.lines.len();
                }
                // The height of the columns of the page the section begins in: a continuous section
                // that begins below the text of another one has less of it (`fold_sections`)
                let top_base = sheet.breaks.last().copied().unwrap_or(frame.y0_mm);
                let first_cap = |y: f32| span - (y - top_base).rem_euclid(span);
                let foot = |l: &Line| if l.cells.is_empty() { 0.0 } else { foot_mm(&sheet, l) };
                for i in uc_done..sheet.lines.len() {
                    let l = &sheet.lines[i];
                    let forced = l.from_body && uc_breaks.contains(&l.para0) && (i == 0 || sheet.lines[i - 1].para0 != l.para0) || uc_cuts.contains(&i);
                    uc_state = Some(match uc_state {
                        None => (0, l.y_mm, first_cap(l.y_mm)),
                        Some((c, y0, cap)) if (forced && l.y_mm > y0 + 0.01) || l.y_mm - y0 > cap - foot(l) => if c + 1 >= n { (0, l.y_mm, span) } else { (c + 1, l.y_mm, cap) },
                        st => st.unwrap(),
                    });
                }
                uc_done = sheet.lines.len();
                // the column the paragraph's first line is in
                let forced = uc_breaks.last() == Some(&para_byte0);
                let my_foot = match block {
                    Block::Para(p) if p.runs.iter().any(|r| !r.text.is_empty()) => {
                        let base = doc.style_pt(p.style_id.as_deref()).unwrap_or(base);
                        0.28 * PT_TO_MM * p.runs.iter().map(|r| r.size_pt.unwrap_or(base)).fold(0.0, f32::max)
                    }
                    _ => 0.0,
                };
                let (k, y0, cap) = match uc_state {
                    None => (0, y, first_cap(y)),
                    Some((c, y0, cap)) if (forced && y > y0 + 0.01) || y - y0 > cap - my_foot => if c + 1 >= n { (0, y, span) } else { (c + 1, y, cap) },
                    Some(st) => st,
                };
                uneven_cols = Some((pg, k, y0, cap, span));
                pg.column_measure_at(k)
            }
            Some(pg) => pg.column_measure_mm(),
            None => frame.measure_mm,
        };
        // この段落に効いている行グリッド(節ごと。節が無ければ文書の用紙)
        let pitch = sect_geo
            .get(bi)
            .map(|pg| pg.line_pitch_pt)
            .unwrap_or_else(|| doc.page.map(|pg| pg.line_pitch_pt).unwrap_or(0.0));
        // 文字グリッドの升(mm)。`linesAndChars` の節だけ。基準の字の大きさ + charSpace
        let pg_now = sect_geo.get(bi).copied().or(doc.page);
        // 升の基準は「標準の字の大きさ」= 既定の段落スタイル(Normal)の大きさ。
        // docDefaults に大きさが無く Normal が 12pt を言う裁判所の書式で、10.5 に
        // なっていた(2026-09-09)
        // **文字グリッドは字ごとに一定の空きを足す**(2026-09-09、Word の PDF で
        // 測った)。`w:charSpace` / 4096 pt が 1 字ごとの空きで、標準の 10.5pt なら
        // 送りが 10.6pt(1 行 40 字)、12pt の字は 12.1pt、負なら詰まる(裁判所の
        // 訴状は 11.95pt)。前は「升の倍数に切り上げ」にしていたので、12pt の字が
        // 10.6pt の升 2 つ(21.2pt)を取り、1 行の字数が半分になっていた
        let moji = match pg_now {
            Some(pg) if pg.char_grid => pg.char_space_pt * PT_TO_MM,
            _ => 0.0,
        };
        if doc.odf_source && matches!(block, Block::Table(_)) {
            cover_pages(&mut sheet, frame, pg_now);
        }
        match block {
            Block::Para(para) => {
                // **浮かぶ表の直後の空の段落は場所を取らない**(Word は表の横に置く)。
                // 行としては持つ(バイトの勘定とカーソルのため)が、y を進めない
                // (the mark of a note is something to show, though it is no letter)
                // (LibreOffice gives it a line, under the table when there is no room beside it)
                if std::mem::take(&mut ukabu)
                    && !doc.odf_source
                    && para.runs.iter().all(|r| r.text.trim().is_empty() && r.fmt.footnote.is_none())
                    && para.images.is_empty()
                    && para.images_new.is_empty()
                    && para.anchors.is_empty()
                    && !para.page_break_before
                    && para.sect.is_none()
                {
                    sheet.lines.push(Line {
                        cells: Vec::new().into(), y_mm: y, from_body: true, x0_mm: 0.0,
                        para0: para_byte0, keep_next: para.keep_next == Some(true), keep_lines: para.keep_lines == Some(true), widow: para.widow_control != Some(false),
                        byte0: para_byte0, cell: None, dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head: 0 });
                    para_byte0 += para.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
                    continue;
                }
                // **段落スタイルが大きさを言っていればそちらが勝ちます。**
                // run の指定はさらに強く、下の break_para が見ます
                let base = doc.style_pt(para.style_id.as_deref()).unwrap_or(base);
                // **書体もスタイルが言います。** run が名乗らない段落の
                // 行送りは、これが引けないと出せません
                let pfont = doc.style_font(para.style_id.as_deref()).or_else(|| doc.font.clone());
                // 改ページ。紙に写すときにここで頁が割れる
                // (A column break of a vertical page, which has one column, starts a new page, as
                // a column break does on a horizontal page with one column)
                if (para.page_break_before || (doc.vertical && para.column_break_before)) && !sheet.lines.is_empty() {
                    // A floating table still open stays on the page it is on
                    if let Some((_, sita)) = ukabu_obi.take() {
                        y = y.max(sita);
                    }
                    // **A page break on the first line of a page makes no
                    // new page.** The last paragraph of a section often holds
                    // the `w:br w:type="page"` itself, and the section break
                    // that ends the paragraph has already started the next
                    // page; Word's non-fiction template has a blank sheet
                    // between its front matter and its first chapter in our
                    // print, and none in Word's (2026-10-17)
                    if !sheet.breaks.last().is_some_and(|b| (y - b).abs() < 0.01) {
                        sheet.breaks.push(y);
                    }
                }
                // **段落の前の空き。** 文書が言っていればそれ、言っていなくて
                // 見出しなら既定の空き(見出しが本文に貼り付いて見えるのを防ぐ)。
                //
                // **文書の頭でも空けます**(2026-09-09、Word の PDF と並べて
                // 見つけた)。前は「上の余白が二重になる」と1行目では空けて
                // いませんでしたが、Word は1頁目の頭でも前の空きを置きます
                // (操作手順書と議事録の見出しが Word より 9.9pt 上にあった)。
                // 頁が自然に変わった所では、紙に割る側(paper)が行の箱の上端を
                // 頁の頭に合わせるので、空きは落ちます。これも Word と同じです
                let low = std::mem::take(&mut zen_ato);
                let mut mae_mm = space_between_mm(low, space_before_mm(para, base), !doc.no_html_auto_space);
                // What is left of it at the head of a page that a break of the file starts
                let page_head_mm = if !doc.space_at_page_start() {
                    0.0
                } else if doc.odf_collapses_page_heads() {
                    // (of a new master page the part that the space below the paragraph before
                    // does not cover: MEASURED on LibreOffice 26.8.3.1, 2026-12-26)
                    let new_master = bi > 0 && matches!(doc.blocks.get(bi - 1), Some(Block::Para(q)) if q.sect.as_ref().is_some_and(|s| !s.continuous));
                    if new_master { (space_before_mm(para, base) - low).max(0.0) } else { 0.0 }
                } else {
                    space_before_mm(para, base)
                };
                // `AddParaTableSpacingAtStart` false: the space before the first paragraph of a
                // page is not added, the first page's too (LibreOffice 25.2.3.2: a paragraph
                // with 12pt before sits at the top margin plus its line, 67.5pt instead of 79.9pt)
                if first_para_of_doc && !doc.space_at_page_start() {
                    mae_mm = 0.0;
                }
                first_para_of_doc = false;
                y += mae_mm;
                if on_odf_grid(para, pitch) && crate::font::odf_grid_squared() {
                    let top = sheet.breaks.last().copied().unwrap_or(frame.y0_mm);
                    y = top + odf_grid_start(y - top, pitch);
                }
                // **段落の背景色の始まり**を覚えます。終わりは行を積んだ
                // 後に分かるので、そこで四角にします
                let shade_top = y;
                // Paragraphs that follow each other with the same borders and indents are one
                // box: the top rule is above the first only, the bottom rule below the last
                let box_prev = bi > 0 && matches!(doc.blocks.get(bi - 1), Some(Block::Para(q)) if boxed_together(q, para));
                let box_next = matches!(doc.blocks.get(bi + 1), Some(Block::Para(q)) if boxed_together(para, q));
                // where the space between this paragraph and the one before it begins
                let gap_top = shade_top - mae_mm;
                // The top rule stands above the text with its `w:space` between them
                // (ECMA-376 17.3.1.7, 17.3.4): the first line starts below both
                // (not for an empty paragraph that only carries a section break, which
                // draws no rule)
                if para.border.aru() && !box_prev && !(para.sect.is_some() && para.runs.iter().all(|r| r.text.trim().is_empty())) {
                    y += para.border.top_pt() * PT_TO_MM;
                }
                // (the page break before the paragraph is in the sheet now)
                if doc.odf_source {
                    cover_pages(&mut sheet, frame, pg_now);
                }
                let covered = odf_bare(para)
                    .then(|| {
                        let high = lh_of(para, frame, base, pfont.as_deref(), pitch);
                        [left_mm(para, base * PT_TO_MM), block_measure - para.right_twips as f32 * 25.4 / 1440.0, y - BASE_UP_MM, y - BASE_UP_MM + high]
                    })
                    .filter(|at| sheet.covers.over(*at))
                    .map(|_| odf_formatted(para));
                let para = covered.as_ref().unwrap_or(para);
                let first_line_no = sheet.lines.len();
                // インデント1段 = 全角2文字ぶん(日本の書類の慣習)
                // **作業のリスト**(`* [ ] やること`)。
                // 印をそのまま組むと `* [ ]` が紙に出ます。この版は
                // 記入欄と同じ ☐ / ☑ で出します(画面の作法を揃える)
                let para_eff_check;
                let mut q = None;
                if para.style_id.as_deref() == Some("チェック") {
                    let mut c = para.clone();
                    if let Some(mark) = take_task_mark(&mut c) {
                        if let Some(r) = c.runs.first_mut() {
                            r.text.insert_str(0, mark);
                        }
                        q = Some(c);
                    }
                }
                let para = if let Some(q) = q {
                    para_eff_check = q;
                    &para_eff_check
                } else {
                    para
                };
                // A multilevel preset of the gallery gives the mark's face and the indent of the level
                let para_eff_preset;
                let para = if let Some(v) = para.list_preset_view() {
                    para_eff_preset = v;
                    &para_eff_preset
                } else {
                    para
                };
                // **コードブロックは等幅で組みます**(2026-08-25)。
                // 本文と同じ字だと、コードなのか文章なのか分かりません。
                // 等幅の書体がこの機械に無ければ、そのまま組みます
                let em = para.runs.first().and_then(|r| r.size_pt).unwrap_or(base) * 25.4 / 72.0;
                let mut indent_mm = left_mm(para, em);
                // 右のインデント(`w:ind w:right`)も行長から引く。**負なら行が右の余白へ
                // 伸びる**(2026-09-09、Word の PDF で測った。厚労省の申出書は
                // `w:right="-1394"` で、行が余白へ 70pt 出る。前は 0 に丸めていたので
                // 折り返しが増え、1 頁が 2 頁になっていた)
                let mut migi_mm = (para.right_twips as f32) * 25.4 / 1440.0;
                // **浮かぶ表の横**にいる段落は、表を避けた幅で組む(2026-09-09)。
                // 表が右にあれば行長を縮め、左にあれば左を空ける。表の下端を過ぎたら
                // 元の幅に戻る。横浜市の届は右の「受付欄」の横に注意書きが並ぶ
                // **A paragraph that would run into a wide floating table
                // goes below it**; one above it stays where it is. Word puts
                // the floating cover table of its business report 56.6mm
                // below the paragraph after it (`w:tblpY`), and that
                // paragraph at the top of the page (2026-10-16)
                if let Some((ue, sita)) = ukabu_obi {
                    if y >= sita - 0.01 {
                        ukabu_obi = None;
                    } else if y + frame.line_height_mm > ue {
                        y = sita;
                        ukabu_obi = None;
                    }
                }
                if let Some((soko, hidari, migi)) = yoke {
                    if y < soko {
                        let aki = 2.5; // `w:leftFromText` / `w:rightFromText` の 142 twip
                        if hidari > block_measure - migi {
                            // 表が右
                            migi_mm = migi_mm.max(block_measure - hidari + aki);
                        } else {
                            // 表が左
                            indent_mm = indent_mm.max(migi + aki);
                        }
                    } else {
                        yoke = None;
                    }
                }
                // A paragraph of columns of different widths is set at the widest one; the narrower
                // columns hold the text back (see `column_floats`)
                let widest = uneven_cols.map_or(block_measure, |(pg, _, _, _, _)| (0..pg.cols()).map(|k| pg.column_measure_at(k)).fold(block_measure, f32::max));
                let measure = (widest - indent_mm - migi_mm).max(em);
                // **塊の印の行は、紙に出しません**(2026-08-25)。
                // `[source,python]` と `----` がそのまま印刷されていました。
                // 印はここからここまでが塊だという合図で、文章ではありません
                // 覚え書き(`//` の行と `////` の塊)も、読む人の物ではないので出しません
                if matches!(para.style_id.as_deref(), Some("ブロックの区切り") | Some("指定の行") | Some("一覧の続き"))
                    || para.style_id.as_deref().is_some_and(crate::adoc::is_hidden_block)
                {
                    // **塊の前後は少し空けます**(2026-09-03)。区切りの印は出さない
                    // ので、空けないと塊の中身が前後の段落にくっついて見えます
                    // (本家の HTML も塊の上下に空きを持ちます)
                    if para.style_id.as_deref() == Some("ブロックの区切り") {
                        y += frame.line_height_mm * 0.4;
                    }
                    para_byte0 += para.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
                    continue;
                }
                let mono = para.style_id.as_deref().is_some_and(crate::adoc::is_mono_block)
                    .then(crate::font::monospace)
                    .flatten()
                    .map(|f| f.name.clone());
                let para_eff_mono;
                let para = if let Some(name) = mono {
                    let mut q = para.clone();
                    for r in &mut q.runs {
                        if r.font.is_none() {
                            r.font = Some(name.clone());
                        }
                    }
                    para_eff_mono = q;
                    &para_eff_mono
                } else {
                    para
                };
                // Bold Yu Mincho in a vertical section (see `font::vertical_bold_shrink_em`)
                let para_eff_vbold = doc.vertical.then(|| vertical_bold(para, pfont.as_deref(), base)).flatten();
                let para = para_eff_vbold.as_ref().unwrap_or(para);
                let marker = match para.list {
                    ListKind::None => {
                        // A heading restarts the numbering of a list without a `list_id`
                        // (AsciiDoc, Markdown). A docx list goes on across a heading and
                        // any other paragraph: its counters belong to the `w:num` and only
                        // an override or a restart rule resets them (ECMA-376 17.9.3,
                        // 17.9.10), so it is only remembered as interrupted.
                        if matches!(para.style, ParaStyle::Heading(_)) && last_list_id.is_none() {
                            counters.clear();
                            kinds.clear();
                        } else {
                            list_interrupted = true;
                        }
                        match (para.outline_num, para.style) {
                            (true, ParaStyle::Heading(lv)) if !doc.outline_num.is_empty() => {
                                // A heading counts one more in its level, the levels above it
                                // that were not used yet count as their first, and the levels
                                // below start again (checked with LibreOffice 25.2: a level 3
                                // heading after a level 1 one shows 1.1.1)
                                let lv = (lv as usize).clamp(1, 10);
                                let start = |k: usize| doc.outline_num.get(k - 1).map_or(1, OutlineLevel::start_value);
                                for k in 1..lv {
                                    if outline_counts[k - 1] == 0 {
                                        outline_counts[k - 1] = start(k);
                                    }
                                }
                                outline_counts[lv - 1] = if outline_counts[lv - 1] == 0 { start(lv) } else { outline_counts[lv - 1] + 1 };
                                outline_counts[lv..].fill(0);
                                outline_label(&doc.outline_num, &outline_counts, lv)
                            }
                            // **註記は印を紙にも出します。** 読むときに
                            // `NOTE: ` を字から外しているので、ここで戻さないと
                            // 紙の上では普通の段落と見分けが付きません
                            _ => admon_heading(para.style_id.as_deref()).map(str::to_string),
                        }
                    }
                    _ => {
                        let tsuzuku = para.list_id.is_some() && para.list_id == last_list_id;
                        if para.list_id.is_some() && !tsuzuku {
                            // Another `w:num`: park the counters of the one that was running
                            // and take up the ones of this list (they are kept per `w:num`,
                            // so a bullet list between two numbered items does not restart
                            // them, ECMA-376 17.9.15)
                            if let Some(old) = last_list_id {
                                parked.insert(old, (std::mem::take(&mut counters), std::mem::take(&mut kinds)));
                            }
                            let (c, k) = parked.remove(&para.list_id.unwrap_or(0)).unwrap_or_default();
                            counters = c;
                            kinds = k;
                        } else if (list_interrupted || last_list_id.is_some()) && !tsuzuku {
                            // An item without a `w:num` of its own (a list made here) between
                            // the items of a numbered one is another list as well: the numbers
                            // of the first are kept for its next item
                            if let Some(old) = last_list_id {
                                parked.insert(old, (std::mem::take(&mut counters), std::mem::take(&mut kinds)));
                            }
                            counters.clear();
                            kinds.clear();
                        }
                        list_interrupted = false;
                        last_list_id = para.list_id;
                        let l = para.indent as usize;
                        counters.truncate(l + 1);
                        kinds.truncate(l + 1);
                        while counters.len() <= l {
                            counters.push(0);
                            kinds.push(ListKind::None);
                        }
                        if kinds[l] != para.list {
                            counters[l] = 0;
                            kinds[l] = para.list;
                        }
                        counters[l] += 1;
                        match (para.list_preset(), list_def(doc, para)) {
                            // An empty paragraph that only ends a section has no number (Euro-Office
                            // `CDocumentNumberingInfoEngine.CheckParagraph`; LibreOffice does the same)
                            _ if para.sect.is_some() && !paragraph_prints(para) => None,
                            (Some((preset, lv)), _) => preset.mark(&counters, lv),
                            (_, Some((id, def))) => docx_mark(&mut list_counts, para, id, def),
                            _ => para.marker_at(&counters),
                        }
                    }
                };
                // ドロップキャップ: 頭の1字を大きな1行として先に置き、
                // 残りは行長をその幅ぶん狭めて組む(docx は、Word が数行だけ回り込むのを、
                // 段落まるごと狭める近似で組む)。
                //
                // **odt の `style:drop-cap`** は行数・字数・字との間を持つ(`dropcap_odf`)。
                // 大きな字は、N 行目のベースラインに立ち、N 行を占めます。字の大きさは、
                // LibreOffice 25.2 の PDF から測った式 `((N - 1) × 行の送り + 0.88 × 本文の大きさ) / 0.66`
                // で決め(Liberation Serif で N = 2 は 37.0pt、N = 3 は 57.9pt)、
                // 狭めるのは最初の N 行だけです
                let mut cap_shift: f32;
                let mut cap_len: usize;
                let mut cap_lines: usize;
                let mut owned_rest: Option<Paragraph>;
                // The lines the drop cap of an odt covers. A paragraph with fewer lines gets a
                // capital that covers the lines there are: of one line it is only set apart
                // (LibreOffice 25.2 does the same: checked with a paragraph of one and of two
                // lines under a drop cap of three and of four lines)
                let mut cap_override: Option<u8> = None;
                let mut col_retried = false;
                let measure_full = measure;
                let mut plan: Option<crate::wrap::WrapPlan>;
                let mut anchor_shift = 0.0f32;
                // The top of the page body the paragraph's first line stands on
                let mut para_page_top: f32;
                let mut plan_floats: Vec<crate::wrap::Float>;
                let (gyou, measure) = loop {
                    cap_shift = 0.0;
                    cap_len = 0;
                    cap_lines = 0;
                    owned_rest = None;
                    let cap_at = sheet.lines.len();
                    let notes_before = note_no;
                if para.dropcap && cap_override != Some(0) {
                    let first = para.runs.first();
                    let odf = para.dropcap_odf.clone().map(|d| DropCapOdf { lines: cap_override.unwrap_or(d.lines), ..d });
                    let take = odf.as_ref().map_or(1, |d| d.length.max(1) as usize);
                    let letters: Vec<char> = first.map(|r| r.text.chars().take(take).collect()).unwrap_or_default();
                    if !letters.is_empty() {
                        let size0 = first.and_then(|r| r.size_pt).unwrap_or(base);
                        let lh = lh_of(para, frame, base, pfont.as_deref(), pitch);
                        let (cap_pt, rows, gap) = match &odf {
                            Some(d) => {
                                let n = d.lines.max(1) as f32;
                                // One line: the capital is the size of the text, set apart
                                // by the distance (what LibreOffice does with a paragraph of
                                // one line)
                                let cap = if n <= 1.0 { size0 } else { ((n - 1.0) * lh / PT_TO_MM + 0.88 * size0) / 0.66 };
                                (cap, n as usize, d.distance_mm)
                            }
                            None => (size0 * 2.8, 0, 1.0),
                        };
                        // The capital is set in its character style when it names one: the
                        // format it states goes over the run's own
                        let mut cap_fmt = first.map(|r| r.fmt.clone()).unwrap_or_default();
                        let mut cap_font = first.and_then(|r| r.font.clone());
                        if let Some(st) = odf.as_ref().and_then(|d| d.style.as_ref()) {
                            let sf = &st.fmt;
                            cap_fmt.bold |= sf.bold;
                            cap_fmt.italic |= sf.italic;
                            cap_fmt.underline |= sf.underline;
                            cap_fmt.strike |= sf.strike;
                            if sf.color.is_some() {
                                cap_fmt.color = sf.color.clone();
                            }
                            if st.font.is_some() {
                                cap_font = st.font.clone();
                            }
                        }
                        let mut cells = Vec::new();
                        let mut x = indent_mm;
                        for &ch in &letters {
                            let w = m.advance_mm(ch, cap_pt);
                            cells.push(Cell { kern_mm: 0.0,
                                ch,
                                x_mm: x,
                                w_mm: w,
                                size_pt: cap_pt,
                                fmt: cap_fmt.clone(),
                                font: cap_font.clone(),
                                off: letters.iter().take(cells.len()).map(|c| c.len_utf8()).sum::<usize>(),
                            });
                            x += w;
                        }
                        cap_len = letters.iter().map(|c| c.len_utf8()).sum();
                        cap_shift = x - indent_mm + gap;
                        cap_lines = rows;
                        // The baseline of the last line it covers (the second line when the
                        // number is not stated)
                        let down = if rows > 0 { rows - 1 } else { 1 };
                        sheet.lines.push(Line {
                            cells: cells.into(),
                            y_mm: y + lh * down as f32,
                            from_body: true,
                            x0_mm: indent_mm,
                            para0: para_byte0,
                            keep_next: para.keep_next == Some(true), keep_lines: para.keep_lines == Some(true), widow: para.widow_control != Some(false),
                            byte0: para_byte0,
                            cell: None,
                            // On the baseline of the text beside it
                            dip_mm: if odf.is_some() { dip_of(para, frame, base, pfont.as_deref(), size0, pitch) } else { 0.0 },
                            foot_mm: None, before_mm: 0.0,
                            head: 0,
                        });
                        let mut rest = para.clone();
                        if let Some(r0) = rest.runs.first_mut() {
                            r0.text = r0.text[cap_len.min(r0.text.len())..].to_string();
                        }
                        // The offsets of the pictures refer to the whole text, so they
                        // move back by the dropped capital; one right after it
                        // becomes the head picture of the first line
                        for im in rest.images.iter_mut().chain(rest.images_new.iter_mut()) {
                            if im.off != 0 && im.off != usize::MAX {
                                im.off = im.off.saturating_sub(cap_len);
                            }
                        }
                        owned_rest = Some(rest);
                    }
                }
                    let para_eff: &Paragraph = owned_rest.as_ref().unwrap_or(para);
                    let measure = (measure_full - cap_shift).max(em);
                    // **Text wraps around the floating drawings** anchored in this paragraph and
                    // the ones above it (Word 16.0 build 20625, 2026-12-11; [`crate::wrap`])
                    let pg_f = pg_now.unwrap_or_default();
                    let body_h_f = (pg_f.h_mm - pg_f.top_mm - pg_f.bottom_mm).max(1.0);
                    // **A wrapped drawing counted from its paragraph that does not fit above the
                    // bottom margin takes the paragraph to the next page** (Word 16.0 build 20625,
                    // 2026-12-11, `bottom3_*`: a 70 pt picture at the paragraph's offset 0 stays
                    // where it is, an 80 pt one starts the next page together with its paragraph)
                    if !para.anchors.is_empty() && cap_lines == 0 && !doc.vertical && !doc.odf_source {
                        let top0 = y - BASE_UP_MM;
                        let p0 = sheet.breaks.iter().map(|b| b - BASE_UP_MM).filter(|b| *b <= top0 + 0.01).fold(frame.y0_mm - BASE_UP_MM, f32::max);
                        let mt = p0 + ((top0 - p0) / body_h_f).floor().max(0.0) * body_h_f;
                        if top0 > mt + 1.0 {
                            let ctx = crate::wrap::Ctx {
                                para_top: top0 - mae_mm, line_top: top0, indent: 0.0, col_w: block_measure,
                                page_left: pg_f.left_mm, page_w: pg_f.w_mm, page_h: pg_f.h_mm,
                                margin_top: mt, top_mm: pg_f.top_mm, body_h: body_h_f,
                                line_h: lh_of(para, frame, base, pfont.as_deref(), pitch), odf: false, para_h: None, box_sizes: None,
                            };
                            let too_low = para.anchors.iter().filter(|a| crate::wrap::counts_from_paragraph(a)).flat_map(|a| crate::wrap::parse_floats(a, &ctx))
                                .any(|f| f.ext[2] >= top0 - 0.02 && match f.kind {
                                    // The paragraph's first line goes under a top-and-bottom drawing; Word moved a 60 pt one whose
                                    // line would end 0.3 pt above the margin, so the line's foot counts (one measured point)
                                    crate::wrap::FloatKind::TopBottom => f.bottom() + lh_of(para, frame, base, pfont.as_deref(), pitch) > mt + body_h_f - 0.2,
                                    _ => f.ext[3] > mt + body_h_f + 0.05,
                                });
                            if too_low {
                                y = mt + body_h_f + BASE_UP_MM;
                                sheet.breaks.push(y);
                            }
                        }
                    }
                    let line_top_f = y - BASE_UP_MM;
                    // (a break holds the y of the line's baseline, as `y` does)
                    let p0_f = sheet.breaks.iter().map(|b| b - BASE_UP_MM).filter(|b| *b <= line_top_f + 0.01).fold(frame.y0_mm - BASE_UP_MM, f32::max);
                    let margin_top_f = p0_f + ((line_top_f - p0_f) / body_h_f).floor().max(0.0) * body_h_f;
                    para_page_top = margin_top_f;
                    if floats_from != Some(bi) {
                        floats_from = Some(bi);
                        seen.set_page(bi, margin_top_f);
                        // The drawings of the pages above do not reach this page
                        floats.retain(|f| (f.page - margin_top_f).abs() < 0.05);
                        late_ctx = None;
                        if !para.anchors.is_empty() {
                            let ctx = crate::wrap::Ctx {
                                para_top: line_top_f - mae_mm, line_top: line_top_f,
                                // Word counts `column` and `margin` from the column's edge, whatever the indent
                                indent: if doc.odf_source { indent_mm } else { 0.0 }, col_w: block_measure,
                                page_left: pg_f.left_mm, page_w: pg_f.w_mm, page_h: pg_f.h_mm,
                                margin_top: margin_top_f, top_mm: pg_f.top_mm, body_h: body_h_f,
                                line_h: lh_of(para, frame, base, pfont.as_deref(), pitch), odf: doc.odf_source,
                                para_h: hint.para_h.get(&bi).copied(),
                                box_sizes: Some(&box_sizes),
                            };
                            if doc.odf_source {
                                for at in para.anchors.iter().flat_map(|a| crate::wrap::drawing_boxes(a, &ctx)) {
                                    sheet.covers.add(line_top_f, at);
                                }
                            }
                            // In an ODF document a drawing aligned on its paragraph is placed from the paragraph's
                            // height of the run before, every run (the other floats are kept from the first run)
                            let dyn_anchor = |a: &String| doc.odf_source && crate::wrap::aligned_on_paragraph(a);
                            let dyn_fl: Vec<crate::wrap::Float> = para.anchors.iter().filter(|a| dyn_anchor(a)).flat_map(|a| crate::wrap::parse_floats(a, &ctx)).collect();
                            if !dyn_fl.is_empty() {
                                seen.dynamic = true;
                                if let Some(ph) = ctx.para_h {
                                    for a in para.anchors.iter().filter(|a| dyn_anchor(a)) {
                                        sheet.anchor_para_h.insert(a.clone(), ph);
                                    }
                                }
                            }
                            for a in para.anchors.iter().filter(|a| crate::wrap::aligned_on_line(a) && !doc.odf_source) {
                                seen.line_box.insert((bi, a.clone()), (line_top_f - margin_top_f, ctx.line_h));
                            }
                            let mine: Vec<crate::wrap::Float> = match (hint.floats.iter().find(|h| h.0 == bi), hint.page(bi)) {
                                // The drawing stays where the first run put it when the lines above it moved
                                // down the page; it moves with its page
                                (Some((_, was_top, fl)), Some(was_page)) => {
                                    anchor_shift = ((line_top_f - margin_top_f) - (was_top - was_page)).max(0.0);
                                    fl.iter().map(|f| f.shifted(margin_top_f - was_page)).collect()
                                }
                                _ => {
                                    late_ctx = Some(ctx);
                                    para.anchors.iter().filter(|a| !is_late_anchor(para, a) && !dyn_anchor(a)).flat_map(|a| crate::wrap::parse_floats(a, &ctx)).collect()
                                }
                            };
                            if mine.iter().any(|f| f.y_range().0 < line_top_f - 0.02) {
                                seen.reach_up = true;
                            }
                            seen.floats.push((bi, line_top_f, mine.clone()));
                            floats.extend(mine);
                            floats.extend(dyn_fl);
                        }
                    }
                    let lh_plan = lh_of(para, frame, base, pfont.as_deref(), pitch);
                    // Drawings of paragraphs below this one on its page that reach up over it
                    // (known from the run before)
                    let ahead: Vec<crate::wrap::Float> = match hint.page(bi) {
                        Some(was_page) => hint.floats.iter().filter(|h| h.0 > bi && hint.page(h.0).is_some_and(|p| (p - was_page).abs() < 0.01))
                            .flat_map(|h| h.2.iter()).map(|f| f.shifted(margin_top_f - was_page)).collect(),
                        None => Vec::new(),
                    };
                    let col_fl = match uneven_cols {
                        Some((pg, k, y0, cap, span)) if cap_lines == 0 && !doc.vertical => {
                            // At most this many lines: every letter a full em, twice over for the
                            // room left at the ends of lines, in the narrowest column
                            let em_mm = para.runs.iter().filter_map(|r| r.size_pt).fold(base, f32::max) * PT_TO_MM;
                            let narrow = (0..pg.cols()).map(|j| pg.column_measure_at(j)).fold(f32::MAX, f32::min);
                            let per_line = ((narrow - indent_mm - migi_mm) / em_mm.max(0.1)).max(1.0);
                            let (chars, ends) = para.runs.iter().fold((0usize, 0usize), |(c, e), r| (c + r.text.chars().count(), e + r.text.matches('\n').count()));
                            let lines = chars as f32 * 2.0 / per_line + ends as f32 + 1.0;
                            // (the last line of a column needs its foot inside it, `foot_mm`)
                            let foot = 0.28 * em_mm;
                            column_floats(&pg, k, y0, cap - foot, span - foot, y, lh_plan, migi_mm, lh_of(para, frame, base, pfont.as_deref(), 0.0), lines)
                        }
                        _ => Vec::new(),
                    };
                    plan_floats = if ahead.is_empty() && col_fl.is_empty() { Vec::new() } else { floats.iter().cloned().chain(ahead).chain(col_fl).collect() };
                    let fl_ref: &[crate::wrap::Float] = if plan_floats.is_empty() { &floats } else { &plan_floats };
                    let mut plan_own = (cap_lines == 0 && !doc.vertical && fl_ref.iter().any(|f| f.bottom() >= y - BASE_UP_MM))
                        .then(|| crate::wrap::WrapPlan::new(fl_ref, indent_mm, indent_mm + measure_full, y - BASE_UP_MM, lh_plan, lh_of(para, frame, base, pfont.as_deref(), 0.0)));
                    let gyou = break_para_with(para_eff, m, if cap_lines > 0 { measure_full } else { measure }, marker.as_deref(),
                                          doc.hyphenate, &mut note_no, base, doc.compress_punct, moji,
                                          doc.wrap_trail_spaces, &doc.kinsoku_rules,
                                          (cap_lines > 0).then_some((cap_lines, cap_shift)), plan_own.as_mut());
                    plan = plan_own;
                    // A paragraph that would leave a single line at the end of a column, or take a
                    // single one to the next, is cut a line earlier or moves whole
                    // (`w:widowControl`, 17.3.1.44; see `fold_columns_at`), and its lines are
                    // set again at the width of the column they come to
                    if let (Some((pg, k, y0, cap, span)), false, true) = (uneven_cols, col_retried, cap_lines == 0 && !doc.vertical) {
                        col_retried = true;
                        let em_mm = para.runs.iter().filter_map(|r| r.size_pt).fold(base, f32::max) * PT_TO_MM;
                        let (n, room) = (gyou.len(), cap - 0.28 * em_mm);
                        let here = (0..n).take_while(|&i| y + i as f32 * lh_plan - y0 <= room).count();
                        let stay = match n - here {
                            0 => here,
                            _ if para.keep_lines.unwrap_or(false) => 0,
                            _ if para.widow_control.unwrap_or(true) && here == 1 => 0,
                            1 if para.widow_control.unwrap_or(true) => if here <= 2 { 0 } else { here - 1 },
                            _ => here,
                        };
                        if stay < here && y > y0 + 0.01 {
                            uc_cuts.push(sheet.lines.len() + stay);
                            uneven_cols = Some(if stay > 0 {
                                (pg, k, y0, y + (stay as f32 - 0.5) * lh_plan - y0 + 0.28 * em_mm, span)
                            } else if k + 1 >= pg.cols() {
                                (pg, 0, y, span, span)
                            } else {
                                (pg, k + 1, y, cap, span)
                            });
                            sheet.lines.truncate(cap_at);
                            note_no = notes_before;
                            continue;
                        }
                    }
                    if para.dropcap_odf.is_some() && cap_lines > gyou.len() {
                        sheet.lines.truncate(cap_at);
                        note_no = notes_before;
                        cap_override = Some(gyou.len().min(u8::MAX as usize) as u8);
                        continue;
                    }
                    break (gyou, measure);
                };
                let para_eff: &Paragraph = owned_rest.as_ref().unwrap_or(para);
                let first_mm = first_line_mm(para_eff, base);
                let marker_len = marker_cells(para, m, marker.as_deref(), base);
                let gyou_kazu = gyou.len();
                // The pictures that stand in the lines, per line; the others
                // (after a line break) stay below
                let mid_by_line = mid_images_by_line(para_eff, &gyou);
                let mut mid_placed = vec![false; para_eff.images.len() + para_eff.images_new.len()];
                for &(k, _) in mid_by_line.iter().flatten() {
                    mid_placed[k] = true;
                }
                // The lines that hold a drawing counted from its own line (not the first line):
                // anchor index and line number
                let late_at: Vec<(usize, usize)> = para.anchors.iter().enumerate().filter(|(_, a)| is_late_anchor(para, a)).filter_map(|(k, a)| {
                    let o = *para.anchor_offs.get(a)?;
                    let n = gyou.iter().rposition(|l| l.first().is_some_and(|c| c.off + cap_len <= o))?;
                    Some((k, n))
                }).collect();
                let mut y_row = y;
                let mut anchor_dy = 0.0f32;
                let mut page_push = 0.0f32;
                let mut line_extra = None;
                for (line_no, mut cells) in gyou.into_iter().enumerate() {
                    // Past the lines the drop cap stands beside, the text has the whole width
                    let (measure, cap_shift) = if cap_lines > 0 && line_no >= cap_lines { (measure_full, 0.0) } else { (measure, cap_shift) };
                    // **The stretch beside floating drawings** this line is set in: its left edge
                    // and width, and the row it stands in (a row holds one line, or several
                    // stretches of one line when a drawing stands in the middle)
                    let slot = plan.as_mut().map(|p| {
                        p.width(line_no);
                        p.slots[line_no].clone()
                    }).filter(|_| !cells.is_empty());
                    let indent_para = indent_mm;
                    let indent_mm = slot.as_ref().map_or(indent_mm, |s| s.x0);
                    let measure = slot.as_ref().map_or(measure, |s| s.width);
                    if let Some(s) = &slot {
                        if s.new_row {
                            let d = s.top - (y - BASE_UP_MM);
                            if d > 0.001 {
                                // The first line of a page that a hard break started stays pushed
                                // under the drawing: the page keeps the push above its top (Word
                                // 16.0, `en_pic_tb_mid`: the line above the anchor paragraph)
                                if line_no == 0 && sheet.breaks.last().is_some_and(|b| y - b <= mae_mm + 0.05) {
                                    page_push = d;
                                }
                                y += d;
                                if line_no == 0 {
                                    anchor_dy = d;
                                }
                            }
                            y_row = y;
                        } else {
                            y = y_row;
                        }
                    }
                    // Only the first line is indented (its measure is already shorter)
                    let indent_of = if line_no == 0 { plan.as_ref().map_or(first_mm, |p| p.first_indent(0, first_mm)) } else { 0.0 };
                    // 頭の1字を除いたぶん、バイト位置を戻す
                    if cap_len > 0 {
                        for c in &mut cells {
                            c.off += cap_len;
                        }
                    }
                    let whole = para;
                    let alone = line_alone(doc, whole, &cells, line_no);
                    let para = alone.as_ref().unwrap_or(whole);
                    // **絵が行より高ければ、行を絵の高さまで広げます。**
                    // Word と同じで、絵の下端が字のベースラインに乗り、
                    // はみ出す分は上へ伸びます。広げないと前の行に重なります
                    let all_im: Vec<&InlineImage> = para_eff.images.iter().chain(para_eff.images_new.iter()).collect();
                    let hikui = lh_of(para, frame, base, pfont.as_deref(), pitch);
                    let extra = odf_extra_mm(doc, para, frame, base, pfont.as_deref(), pitch);
                    y += line_extra.replace(extra).map_or(0.0, |before| extra - before);
                    // What the text of the line has above and below its baseline,
                    // for a picture that is aligned to the line
                    let moji_ue = crate::font::agari_em(pfont.as_deref())
                        .map(|e| e * base * PT_TO_MM)
                        .filter(|v| *v > 0.0 && *v <= hikui)
                        .unwrap_or(hikui * 0.8);
                    let moji_shita = crate::font::ashi_em(pfont.as_deref())
                        .map(|e| e * base * PT_TO_MM)
                        .unwrap_or(base * 0.2 * PT_TO_MM);
                    let (mid_up, mid_down) = mid_extent(&all_im, &mid_by_line[line_no], moji_ue, moji_shita);
                    let e_h = (if line_no == 0 { atama_no_gazou_takasa(para_eff) } else { 0.0 }).max(mid_up);
                    // A picture that hangs below the baseline lengthens the line
                    let down_extra = (mid_down - moji_shita).max(0.0);
                    // The picture stands on the baseline and its top is the
                    // line box's top, so the baseline moves down by what the
                    // picture exceeds the text's ascent, not the whole line
                    // height. With the line height the picture began at the
                    // previous baseline, 7pt above Word's (2026-09-20,
                    // sample/事業のご報告.docx)
                    let agari = moji_ue;
                    // A line of a picture alone is a box of the picture's
                    // height starting at the box top; only a picture beside
                    // text moves the baseline (Word's PDF of the sample
                    // report: the text after each chart starts at the
                    // picture's bottom, 2026-09-20)
                    let gazou_dake = cells.is_empty() && line_no == 0 && e_h > 0.0;
                    if !gazou_dake && e_h > agari {
                        y += e_h - agari;
                    }
                    // **前の行の字の足より上に絵を出しません。** 上の広げ方は
                    // この段落の行間で数えていますが、このベースラインまでの
                    // 空きを作ったのは前の段落の行間です。行間 1.5 の段落に
                    // 数式を置くと、前の段落が 1.0 なら絵が 3mm ほど前の行に
                    // 食い込んでいました(2026-09-02、writer の画面で見えた)。
                    // 前のベースラインに書体の足の深さを足した所を絵の上端の
                    // 上限にして、足りなければそこまで下げます
                    // (A line of an odt with a spacing under 100% does go over the line above)
                    let squeezed = doc.odf_source && !gazou_dake && e_h > agari && para.line_pt.is_none() && para.spacing() < 1.0;
                    if e_h > 0.0 && !squeezed {
                        if let Some(mae) = sheet.lines.iter().rev().find(|l| l.from_body).map(|l| l.y_mm) {
                            // 足の深さは **行の箱の高さ − 上がり** です。
                            // `1 - 上がり` だと、行の箱が 1em より高い書体
                            // (ＭＳ 明朝は 1.292em)で 0 になり、絵が前の行の
                            // 字に重なります(2026-09-02)
                            let ashi = crate::font::ashi_em(pfont.as_deref())
                                .map(|e| e * base * PT_TO_MM)
                                .unwrap_or(base * 0.2 * PT_TO_MM);
                            // (a picture-only line starts at its box top,
                            // BASE_UP_MM above y; a picture beside text ends
                            // on the baseline y)
                            let hitsuyou = mae + ashi + if gazou_dake { BASE_UP_MM } else { e_h };
                            if y < hitsuyou {
                                y = hitsuyou;
                            }
                        }
                    }
                    // A drawing that stands alone in its line does not go beside a floating
                    // drawing when it does not fit beside it: the line moves down below it
                    // (Word 16.0 build 20625, 2026-12-11; ECMA-376 20.4.2.17)
                    if gazou_dake && cells.is_empty() {
                        let w = atama_no_gazou_mm(para_eff);
                        // where the drawing starts, as the placing of a lone drawing below does
                        let aki = (measure - w).max(0.0);
                        let left = indent_mm + cap_shift + match para.align {
                            Align::Center => aki / 2.0,
                            Align::Right => aki,
                            _ => 0.0,
                        };
                        for _ in 0..floats.len() + 1 {
                            let top = y - BASE_UP_MM;
                            let hit = floats.iter().find(|f| {
                                f.hits(top, top + e_h) && {
                                    let (xa, xb) = f.x_span(top, top + e_h);
                                    left < xb && left + w > xa
                                }
                            });
                            match hit {
                                Some(f) => y = f.bottom() + crate::wrap::BELOW_MM + BASE_UP_MM,
                                None => break,
                            }
                        }
                    }
                    // **Lines that hold a drawing on a document grid** (Word 16.0 build 20625,
                    // 2026-12-11, [`picture_line`] and [`picture_text_line`]). A drawing alone
                    // makes the line the grid-rounded height with the drawing centred; a
                    // drawing beside text rounds the whole line up to the pitch and centres
                    // its content. Text-only lines are as before
                    let sizen_nat = syotai_lh_mm(para, base, pfont.as_deref())
                        .unwrap_or(frame.line_height_mm * para_scale(para));
                    // The extent a drawing asks for above and below (`wp:effectExtent`) counts in
                    // its line, but not in an `exact` one (the drawing's own height rules there)
                    let (box_h, box_t) = if gazou_dake && !matches!(para.line_pt, Some((_, true))) {
                        para_eff.images.iter().chain(para_eff.images_new.iter())
                            .filter(|im| im.off == 0)
                            .map(|im| { let (t, b) = im.valign.effect_mm(); (im.h_mm + t + b, t) })
                            .fold((e_h, 0.0f32), |a, b| if b.0 > a.0 { b } else { a })
                    } else {
                        (e_h, 0.0)
                    };
                    let pic_alone = if gazou_dake && !doc.odf_source {
                        picture_line(para, box_h, sizen_nat, pitch).map(|(l, top)| (l, top + box_t))
                    } else {
                        None
                    };
                    let pic_text = if !gazou_dake && e_h > agari && !doc.odf_source && para.line_pt.is_none()
                        && pitch > 0.0 && para.snaps_to_grid()
                    {
                        let natural = (e_h - agari) + sizen_nat + down_extra;
                        Some(picture_text_line(para, natural, pitch))
                    } else if squeezed {
                        // As a picture alone ([`odf_picture_line_mm`], [`odf_picture_shift_mm`]): the
                        // whole line, picture and descent, times the factor, and the baseline at
                        // 80% of it
                        let size_pt = cells.iter().map(|c| c.size_pt).fold(0.0f32, f32::max);
                        let size_pt = if size_pt > 0.0 { size_pt } else { base * para_scale(para) };
                        let ascent = crate::font::agari_em(pfont.as_deref()).map_or(sizen_nat * 0.8, |e| e * size_pt * PT_TO_MM);
                        let line = (e_h + (sizen_nat - ascent).max(0.0) + down_extra) * para.spacing();
                        let dip = dip_of(para, frame, base, pfont.as_deref(), size_pt, pitch);
                        Some((line, line * 0.8 - BASE_UP_MM - dip - (e_h - agari)))
                    } else {
                        None
                    };
                    // The text of such a line is centred with the drawing, not in a grid
                    // line of its own
                    let sage_pic = if pic_text.is_some() && !squeezed { (grid_up(sizen_nat, pitch) - sizen_nat) / 2.0 } else { 0.0 };
                    if let Some((_, shift)) = pic_text {
                        y += shift;
                    }
                    if cells.is_empty() {
                        // 空の段落も**行として持つ**。持たないと、後ろの行の
                        // バイト勘定が1つずつずれて、カーソルが本文とずれる
                        // The caret stands where this line's text would
                        // start, so an empty centred paragraph keeps it in
                        // the middle and an indented one at the indent
                        let aki0 = (measure - indent_of).max(0.0);
                        // The line is recorded at the drawing's top, which the pager looks for
                        // (a drawing above the line, in an `exact` line, stays where it is)
                        let t_pic = pic_alone.map_or(0.0, |(_, t)| t);
                        let y_line = y + t_pic.max(0.0);
                        let empty_foot = (e_h <= 0.0).then(|| {
                            let ends = closes_page(doc, bi);
                            let below = hikui - BASE_UP_MM;
                            if ends {
                                f32::MIN / 4.0
                            } else if doc.odf_source {
                                // LibreOffice wants room for the whole line (MEASURED on 26.8.3.1,
                                // 2026-12-26: 17.4pt lines, the last 1 to 2pt too low, made a page)
                                below
                            } else {
                                below.min(0.28 * base * PT_TO_MM)
                            }
                        });
                        sheet.lines.push(Line {
                            cells: Vec::new().into(), y_mm: y_line, from_body: true,
                            para0: para_byte0,
                            keep_next: para.keep_next == Some(true), keep_lines: para.keep_lines == Some(true), widow: para.widow_control != Some(false),
                            x0_mm: indent_mm + cap_shift + indent_of + match para.align {
                                Align::Center => aki0 / 2.0,
                                Align::Right => aki0,
                                _ => 0.0,
                            },
                            byte0: para_byte0 + if line_no > 0 { whole.text_len() } else { cap_len }, cell: None, dip_mm: 0.0, foot_mm: empty_foot, before_mm: 0.0, head: 0 });
                        // 字が無くても絵は置きます(絵だけの段落)
                        if line_no == 0 && e_h > 0.0 {
                            let hiroi: f32 = atama_no_gazou_mm(para_eff);
                            let aki = (measure - hiroi).max(0.0);
                            let mut ix = indent_mm + cap_shift + match para.align {
                                Align::Center => aki / 2.0,
                                Align::Right => aki,
                                _ => 0.0,
                            };
                            for im in para_eff.images.iter().chain(para_eff.images_new.iter()) {
                                if im.off != 0 {
                                    continue;
                                }
                                let up = if doc.odf_source && para.line_pt.is_none() { odf_picture_shift_mm(e_h, para.spacing()) } else { 0.0 };
                                oku_gazou(&mut sheet, im, [ix, y_line - BASE_UP_MM + (t_pic - t_pic.max(0.0)) + im.valign.margins_mm().0 - up, im.w_mm, im.h_mm]);
                                ix += im.w_mm;
                            }
                        }
                        // Floating drawings hang from this paragraph
                        if line_no == 0 {
                            for a in para.anchors.iter().filter(|a| !late_at.iter().any(|(k, _)| std::ptr::eq(&para.anchors[*k], *a))) {
                                if anchor_shift > 0.001 {
                                    sheet.anchor_keep.insert(a.clone(), anchor_shift);
                                }
                                let ay = if doc.odf_source { None } else { line_anchor_y(bi, a, hint, &mut sheet, para_page_top, hikui) };
                                sheet.anchors_at.push((a.clone(), if doc.odf_source { indent_para } else { 0.0 }, ay.unwrap_or(y - anchor_dy - crate::wrap::space_above(a, mae_mm))));
                            }
                        }
                        // A line of an object alone in an ODF paragraph with a proportional
                        // line spacing under 100% is the object's height times the factor
                        // (LibreOffice 25.2: 28.35pt, 22.65pt and 14.15pt for 100%, 80% and
                        // 50% with a 1.0cm picture, and the same ratios with 1.224cm and
                        // 2.0cm pictures; checked in its PDFs on 2026-11-11). Over 100% it adds
                        // a part that depends on the face, which is not done here
                        let gazou_mm = if doc.odf_source && para.line_pt.is_none() {
                            odf_picture_line_mm(e_h.max(odf_object_floor(doc, sizen_nat)), odf_spacing_mm(para, base, hikui), para.spacing())
                        } else {
                            e_h.max(hikui)
                        };
                        y += match pic_alone {
                            Some((l, _)) => l,
                            None if gazou_dake => gazou_mm,
                            None => hikui,
                        };
                        continue;
                    }
                    // 揃え。**行の幅と行長の差を、どこに置くか**の話でしかない
                    // 行長を超える行は、先に約物を詰めます(Word の句読点の詰め)
                    let mut cells = cells;
                    let w = tsumeru(&mut cells, measure - indent_of, doc.compress_punct);
                    // Spaces that end a wrapped line are not part of the line when it is centred
                    // or set flush right (Word 16.0, 2026-12-11: English lines in a stretch of
                    // 165 pt start 1.4 pt (half a space) further left than ours did)
                    let trail: f32 = cells.iter().rev().take_while(|c| c.ch == ' ').map(|c| c.w_mm).sum();
                    let slack_t = (measure - indent_of - (w - trail)).max(0.0);
                    let x = indent_mm + cap_shift + indent_of + match para.align {
                        Align::Left | Align::Justify | Align::Distribute => 0.0,
                        Align::Center => slack_t / 2.0,
                        Align::Right => slack_t,
                    };
                    // 均等割付: 差を字間に等しく配る(最後の行も配る)。
                    //
                    // **両端揃え(docx の `w:jc="both"`)は最後の行を配りません**
                    // (2026-09-01)。前は左揃えと同じ扱いだったので、右端が
                    // 揃わず、内閣府の調査票は行末が元より最大 26pt 手前で
                    // 終わっていました。
                    let owari = line_no + 1 == gyou_kazu;
                    let at_break = cells.last().is_some_and(|c| c.ch == '\n');
                    let grid = on_char_grid(para, moji);
                    let kubaru = para.align == Align::Distribute
                        || (para.align == Align::Justify && !owari && (doc.kinsoku_rules.spread_at_break || !at_break));
                    // **The spaces that end a justified line hang past its edge**: the text before them
                    // is spread over the line's width (Word 16.0, 2026-12-11: English lines in the
                    // stretch beside a picture end at the stretch's edge)
                    let gap = if kubaru {
                        let end = cells.iter().rposition(|c| !matches!(c.ch, ' ' | '\n')).map_or(cells.len(), |i| i + 1);
                        let room = (measure - indent_of - cells[..end].iter().map(|c| c.w_mm).sum::<f32>()).max(0.0);
                        if end >= 2 { room / (end - 1) as f32 } else { 0.0 }
                    } else {
                        0.0
                    };
                    // **頭の画像は、この行の字の左に置きます**(2026-09-01)。
                    // 幅は `first_line_mm` が字下げとして空けてあるので、
                    // 揃えの計算はもう済んでいます
                    if line_no == 0 {
                        let mut ix = x - atama_no_gazou_mm(para_eff);
                        for im in para_eff.images.iter().chain(para_eff.images_new.iter()) {
                            if im.off != 0 {
                                continue;
                            }
                            // 絵の下端を行のベースラインに合わせます(Word と同じ)
                            let base_y = if pic_text.is_some() {
                                y + dip_of(para, frame, base, pfont.as_deref(), cells.iter().map(|c| c.size_pt).fold(0.0f32, f32::max).max(1.0), pitch) - sage_pic
                            } else {
                                y
                            };
                            oku_gazou(&mut sheet, im, [ix, base_y - im.h_mm - im.valign.margins_mm().1, im.w_mm, im.h_mm]);
                            ix += im.w_mm;
                        }
                        // Floating drawings hang from this paragraph
                        for a in para.anchors.iter().filter(|a| !late_at.iter().any(|(k, _)| std::ptr::eq(&para.anchors[*k], *a))) {
                            // (the paragraph's own left edge, not where the stretch beside a drawing starts)
                            if anchor_shift > 0.001 {
                                    sheet.anchor_keep.insert(a.clone(), anchor_shift);
                                }
                            let ay = if doc.odf_source { None } else { line_anchor_y(bi, a, hint, &mut sheet, para_page_top, hikui) };
                            sheet.anchors_at.push((a.clone(), if doc.odf_source { x - (indent_mm - indent_para) } else { 0.0 }, ay.unwrap_or(y - anchor_dy - crate::wrap::space_above(a, mae_mm))));
                        }
                    }
                    // A drawing counted from the line that holds it hangs from this line
                    for &(k, n) in &late_at {
                        if n != line_no {
                            continue;
                        }
                        let a = &para.anchors[k];
                        if let Some(c) = &late_ctx {
                            // first run: the floats are computed from this line's top and the
                            // next run takes them from the hints
                            let ctx = crate::wrap::Ctx { line_top: y - BASE_UP_MM, line_h: hikui, ..*c };
                            let fl: Vec<crate::wrap::Float> = crate::wrap::parse_floats(a, &ctx);
                            if !fl.is_empty() {
                                if let Some(e) = seen.floats.iter_mut().rev().find(|e| e.0 == bi) {
                                    e.2.extend(fl.iter().cloned());
                                }
                                seen.reach_up = true;
                            }
                            if crate::wrap::aligned_on_line(a) && !doc.odf_source {
                                seen.line_box.insert((bi, a.clone()), (y - BASE_UP_MM - c.margin_top, hikui));
                            }
                        }
                        let ay = if doc.odf_source { None } else { line_anchor_y(bi, a, hint, &mut sheet, para_page_top, hikui) };
                        sheet.anchors_at.push((a.clone(), if doc.odf_source { x - (indent_mm - indent_para) } else { 0.0 }, ay.unwrap_or(y - crate::wrap::space_above(a, mae_mm))));
                    }
                    // 幅はもう詰めてあるので、ここは並べるだけ
                    let blank: f32 = cells.iter().rev().take_while(|c| matches!(c.ch, ' ' | '\u{3000}' | '\n')).map(|c| c.w_mm).sum();
                    let too_long = para.align == Align::Justify && !grid && crate::font::odf_shrinks() && w - blank > measure - indent_of + FIT_EPS_MM;
                    if doc.odf_source && (kubaru || too_long) {
                        odf_spread(&mut cells, x, measure - indent_of, too_long, &doc.kinsoku_rules);
                    } else {
                        narabe(&mut cells, x, gap);
                    }
                    // The pictures that stand in this line, on its baseline
                    // (The text is drawn `dip` below `y`, and the picture stands on that baseline)
                    if !mid_by_line[line_no].is_empty() {
                        let size_pt = cells.iter().map(|c| c.size_pt).fold(0.0f32, f32::max);
                        let size_pt = if size_pt > 0.0 { size_pt } else { base * para_scale(para) };
                        let dip = dip_of(para, frame, base, pfont.as_deref(), size_pt, pitch) - sage_pic;
                        put_mid_images(&mut sheet, para_eff, &cells, &mid_by_line[line_no], y + dip, moji_ue, moji_shita);
                    }
                    // ルビ。同じ読みの連なりの上に、半分の大きさの行を置く。
                    // 基底より狭ければ中付き(字間を等配)、広ければ中央から
                    // はみ出す(v1 — 基底を広げる詰めはまだしない)
                    {
                        let mut i = 0usize;
                        while i < cells.len() {
                            let Some(rt) = cells[i].fmt.ruby.clone() else {
                                i += 1;
                                continue;
                            };
                            let mut j = i + 1;
                            while j < cells.len()
                                && cells[j].fmt.ruby.as_deref() == Some(rt.as_str())
                            {
                                j += 1;
                            }
                            let x0 = cells[i].x_mm;
                            let x1 = cells[j - 1].x_mm + cells[j - 1].w_mm;
                            let pt = cells[i].size_pt / 2.0;
                            let rw: f32 =
                                rt.chars().map(|c| m.advance_mm(c, pt)).sum();
                            let n = rt.chars().count();
                            let gap = if n >= 1 && rw < (x1 - x0) {
                                ((x1 - x0) - rw) / (n as f32 + 1.0)
                            } else {
                                0.0
                            };
                            let mut rx = if gap > 0.0 {
                                x0 + gap
                            } else {
                                (x0 + x1 - rw) / 2.0
                            };
                            let mut rcells = Vec::new();
                            for ch in rt.chars() {
                                let w = m.advance_mm(ch, pt);
                                rcells.push(Cell { kern_mm: 0.0,
                                    ch,
                                    x_mm: rx,
                                    w_mm: w,
                                    size_pt: pt,
                                    off: cells[i].off,
                                    fmt: CharFormat::default(),
                                    font: cells[i].font.clone(),
                                });
                                rx += w + gap;
                            }
                            sheet.lines.push(Line {
                                cells: rcells.into(),
                                // 行送りの空き(黄金比の余白)の中、基底の頭の上
                                y_mm: y - frame.line_height_mm * 0.45,
                                from_body: false,
                                x0_mm: x,
                                para0: usize::MAX,
                                keep_next: false, keep_lines: false,
                                widow: false,
                                byte0: para_byte0 + cells[i].off,
                                cell: None,
                                dip_mm: 0.0,
                                foot_mm: None, before_mm: 0.0,
                                head: 0,
                            });
                            i = j;
                        }
                    }
                    // 行頭の字の段落内位置から、本文の絶対位置を出す。
                    // 箇条書きの印は off=0 で入っているので、最小値を取れば
                    // 1行目(印+本文頭)も続きの行も正しく出る
                    let byte0 = para_byte0
                        + cells.iter().map(|c| c.off).min().unwrap_or(0);
                    let size_pt = cells.iter().map(|c| c.size_pt).fold(0.0f32, f32::max);
                    let size_pt = if size_pt > 0.0 { size_pt } else { base * para_scale(para) };
                    // **An ODF line stands on the baseline of its tallest ascent**, taken from the
                    // faces the characters are set in, not from the face of the paragraph style.
                    // LibreOffice 25.2 sets "TITLE" of a style that names the missing Century
                    // Gothic in DejaVu Serif, whose ascent is 0.928em, and puts the first baseline
                    // 44.55pt below the top at 48pt (0.928em), where the Noto Sans CJK JP that the
                    // name finds here gave 1.16em and a baseline 10.7pt lower (checked in its PDFs
                    // on 2026-11-11)
                    let (dip_size, dip_font) = if doc.odf_source {
                        tallest_face(para, &cells, &pfont).unwrap_or((size_pt, pfont.clone()))
                    } else {
                        (size_pt, pfont.clone())
                    };
                    let mut dip_mm = dip_of(para, frame, base, dip_font.as_deref(), dip_size, pitch) - sage_pic;
                    if doc.odf_source && para.line_pt.is_none() {
                        dip_mm += cells.iter().filter_map(|c| c.fmt.border()).map(|b| (b.w_pt + b.pad_pt) * PT_TO_MM).fold(0.0, f32::max);
                    }
                    sheet.lines.push(Line { cells: cells.into(), y_mm: y, from_body: true, x0_mm: x,
                                            para0: para_byte0, keep_next: para.keep_next == Some(true), keep_lines: para.keep_lines == Some(true), widow: para.widow_control != Some(false), byte0,
                                            cell: None, dip_mm,
                                            // **What this paragraph asks for above itself**, not
                                            // what was left after the paragraph above laid its own
                                            // space. At a page boundary the space above belongs to
                                            // the page before, and Word puts this paragraph's own
                                            // space on the new page
                                            // (an odt with `AddParaTableSpacingAtStart` false keeps no space at the top of a page)
                                            // (An empty line of 1pt stands for the page break before a table of an odt)
                                            foot_mm: para.line_pt.filter(|l| doc.odf_source && *l == (1.0, true)).map(|_| PT_TO_MM - BASE_UP_MM),
                                            before_mm: if line_no == 0 { page_head_mm + page_push } else { 0.0 },
                                            head: if line_no == 0 { marker_len } else { 0 } });
                    if doc.vertical {
                        // the height of this line becomes the width of its column
                        sheet.vert_lh.push((y, lh_body(doc, para, frame, base, pfont.as_deref(), pitch)));
                    }
                    y += match pic_text {
                        Some((l, shift)) => l - (e_h - agari) - shift,
                        None => {
                            let last = line_no + 1 == gyou_kazu;
                            let less = if last { odf_last_line_less(para, frame, base, pfont.as_deref(), pitch, false) } else { 0.0 };
                            lh_body(doc, para, frame, base, pfont.as_deref(), pitch) + down_extra - less
                        }
                    };
                }
                // A paragraph with fewer lines than its drop cap covers is as high as the cap:
                // the capital hangs down the lines the text does not fill (LibreOffice pads the
                // paragraph, so the paragraph after it starts below the capital)
                if cap_lines > gyou_kazu {
                    y += (cap_lines - gyou_kazu) as f32 * lh_body(doc, para, frame, base, pfont.as_deref(), pitch);
                }
                // **The change bar** of tracked changes ([`crate::revision`]): a
                // vertical line in the left margin along the lines that hold a
                // change, as Word draws it. The paper and the screen draw the
                // rule as they draw any other, so they agree
                if para.has_revisions() && !doc.vertical {
                    let lh = lh_of(para, frame, base, pfont.as_deref(), pitch);
                    let head = !para.rev.mark.is_empty()
                        || para.rev.ppr_change.is_some()
                        || !para.rev.num.is_empty();
                    let mut run: Option<(f32, f32)> = None;
                    let lines = &sheet.lines[first_line_no.min(sheet.lines.len())..];
                    let mut bars: Vec<(f32, f32)> = Vec::new();
                    for (k, ln) in lines.iter().enumerate() {
                        let changed = (k == 0 && head)
                            || ln.cells.iter().any(|c| c.fmt.rev.is_some() || c.fmt.rpr_change.is_some());
                        let (top, bottom) = (ln.y_mm - lh * 0.8, ln.y_mm + lh * 0.2);
                        match (&mut run, changed) {
                            (Some(r), true) => r.1 = bottom,
                            (None, true) => run = Some((top, bottom)),
                            (Some(_), false) => bars.extend(run.take()),
                            (None, false) => {}
                        }
                    }
                    bars.extend(run.take());
                    for (top, bottom) in bars {
                        sheet.rules.push(Rule { at: [-REV_BAR_MM, top, -REV_BAR_MM, bottom], pt: 1.0, rgb: None, dash: 0 });
                    }
                }
                // **段落の罫線**(docx の `w:pBdr`)。記入欄の下線はこれです。
                // 前は「囲みが付いている」という札だけで、辺の区別も無く、
                // 紙にも出していませんでした(2026-09-01 発注者
                // 「このラインはなんでできていますか」)。
                //
                // `w:between` は同じ指定の段落が続くときの間の線ですが、
                // どちらも段落の下に1本引けば同じ見え方になります
                // **節の区切りだけの段落には引きません**(2026-09-03)。
                //
                // `w:pPr` の中に `w:sectPr` を持つ段落は、節の区切りの印
                // そのものです。字が無ければ Word も LibreOffice も行として
                // 組まず、罫線も引きません。最小の docx を5通り作って
                // 確かめました:
                //
                //   空の段落 + 罫線                 → 引く
                //   空の段落 + 罫線 + 節の区切り     → **引かない**
                //   字のある段落 + 罫線             → 引く
                //   字のある段落 + 罫線 + 節の区切り → 引く
                //   空の段落 + 罫線 + 続きの節       → **引かない**
                //
                // 内閣府の調査票は、相談窓口のテキストボックスを留めるためだけの
                // 空の段落が節の区切りを持っていて、その罫線が4ページ目の頭に
                // 出ていました(2026-09-03 発注者)
                let sect_dake = para.sect.is_some()
                    && para.runs.iter().all(|r| r.text.trim().is_empty());
                if para.border.aru() && !sect_dake {
                    // The box stands outside the text as Euro-Office draws it
                    // (`Paragraph.js`, the side lines and `drawHorizontalBorder`): the left line
                    // is 0.5 mm, its `w:space` and its own width left of the text, the right
                    // line the same to the right, whatever the space is, 0 as well. The top
                    // and bottom rules run between the outer edges of these two lines
                    let hang = (para.first_line_twips.min(0) as f32) * 25.4 / 1440.0;
                    let (tx0, tx1) = (indent_mm + hang, indent_mm + measure);
                    let pen_w = |side: usize| para.border.width_of(side);
                    let pen_sp = |side: usize| para.border.space_of(side);
                    let out_l = if para.border.left { (0.5 + (pen_w(1) + pen_sp(1)) * PT_TO_MM, 0.5 + (pen_sp(1) + pen_w(1) / 2.0) * PT_TO_MM) } else { (0.0, 0.0) };
                    let out_r = if para.border.right { (0.5 + (pen_w(3) + pen_sp(3)) * PT_TO_MM, 0.5 + (pen_sp(3) + pen_w(3) / 2.0) * PT_TO_MM) } else { (0.0, 0.0) };
                    let (x0, x1) = (tx0 - out_l.0, tx1 + out_r.0);
                    let (vx0, vx1) = (tx0 - out_l.1, tx1 + out_r.1);
                    // **The rules make the paragraph taller** (2026-09-01): the top rule's
                    // width and `w:space` were added above the first line when it was laid
                    // (see `shade_top`), the bottom ones are added here.
                    //
                    // **The bottom rule stands under the last line's box.** `y` is the top
                    // of the line that would follow, and a line's `y_mm` is its box top plus
                    // [`BASE_UP_MM`], so the box ends at `y - BASE_UP_MM`. The rule's centre is
                    // `w:space` and half its width below that, whatever the size of the
                    // text. (Before, the descent was taken in proportion to the line height,
                    // which drew the rule through the lower half of the glyphs of a 26pt
                    // title.)
                    let sita = y - BASE_UP_MM + (pen_sp(2) + pen_w(2) / 2.0) * PT_TO_MM;
                    // A paragraph that goes on in the same box without a `between` rule takes
                    // no room for a bottom rule
                    if !box_next || para.border.between {
                        y += para.border.bottom_pt() * PT_TO_MM;
                    }
                    // The top rule's centre is half its width below the top of the first
                    // line's box
                    let ue = if para.border.top && !box_prev {
                        shade_top - BASE_UP_MM + pen_w(0) * PT_TO_MM / 2.0
                    } else {
                        // The rule between two paragraphs, drawn above the second one
                        // inside the space the first one left below itself (measured
                        // against LibreOffice, see below)
                        shade_top - lh_of(para, frame, base, pfont.as_deref(), pitch) * 0.8
                    };
                    // **`w:between` is the line between paragraphs of one box.**
                    //
                    // LibreOffice's reader treats it so (`DomainMapper.cxx`,
                    // `LN_CT_PBdr_between` and `DomainMapper_Impl::
                    // handlePreviousParagraphBorderInBetween`): the line is drawn
                    // **above the second paragraph** and the first one's bottom line
                    // is not drawn. (Measured on the Cabinet Office's questionnaire,
                    // 2026-09-03: the answer fields.)
                    //
                    // The left and right lines run through the space between the paragraphs of
                    // the box: this paragraph's lines start where the space after the one before
                    // ended and end after its own space after when another paragraph follows
                    let v_top = if box_prev { gap_top - BASE_UP_MM } else { ue };
                    let v_bottom = if box_next { y + space_after_mm(para, base) - BASE_UP_MM } else { sita };
                    // Each side is drawn with the width and the colour of its own
                    // pen when the file stated one (`w:sz` and `w:color` of
                    // `w:top`, ..., ECMA-376 17.3.1.24); without one, as before
                    let draw = |sheet: &mut Sheet, side: usize, at: [f32; 4]| match para.border.pens[side] {
                        Some(p) if !p.is_none() => {
                            let n = p.lines();
                            let pt = p.line_pt() * (2 * n as usize - 1) as f32;
                            sheet.rules.extend(Rule { at, pt, rgb: p.rgb(), dash: p.dash() }.hiraku(n));
                        }
                        _ => sheet.rules.push(Rule::new(at)),
                    };
                    if box_prev {
                        if para.border.between {
                            draw(&mut sheet, 4, [x0, ue, x1, ue]);
                        }
                    } else if para.border.top {
                        draw(&mut sheet, 0, [x0, ue, x1, ue]);
                    }
                    if para.border.bottom && !box_next {
                        draw(&mut sheet, 2, [x0, sita, x1, sita]);
                    }
                    if para.border.left {
                        draw(&mut sheet, 1, [vx0, v_top, vx0, v_bottom]);
                    }
                    if para.border.right {
                        draw(&mut sheet, 3, [vx1, v_top, vx1, v_bottom]);
                    }
                }
                // **段落の背景色**(2026-08-27)。模型に在り、画面は塗って
                // いたのに、組む所で落としていたので紙と PDF に出ていません
                // でした。註記の帯も見出しの背景も印刷で消えます
                if let Some(c) = para.shade.as_deref() {
                    let mut h = (y - shade_top).max(lh_of(para, frame, base, pfont.as_deref(), pitch));
                    // Paragraphs that are one box and all have a shading are filled through the
                    // space between them: this one down to the next (Euro-Office,
                    // `Paragraph.js` shading: the space after is filled when the next paragraph
                    // is in the group and has a shading too)
                    if box_next && matches!(doc.blocks.get(bi + 1), Some(Block::Para(q)) if q.shade.is_some()) {
                        h += space_after_mm(para, base);
                    }
                    // A box with a left or right line is filled out to the lines
                    let (fl, fr) = if para.border.aru() && !sect_dake {
                        let side = |on: bool, i: usize| if on { 0.5 + (para.border.width_of(i) + para.border.space_of(i)) * PT_TO_MM } else { 0.0 };
                        (side(para.border.left, 1), side(para.border.right, 3))
                    } else {
                        (0.0, 0.0)
                    };
                    let up = if box_prev && matches!(doc.blocks.get(bi - 1), Some(Block::Para(q)) if q.shade.is_some()) { mae_mm } else { 0.0 };
                    h += up;
                    sheet.fills.push((
                        [indent_mm - fl, shade_top - up - lh_of(para, frame, base, pfont.as_deref(), pitch) * 0.8, measure + fl + fr, h],
                        c.to_string(),
                    ));
                }
                // The height of an ODF paragraph after its text wrapped, for a drawing aligned on it
                if doc.odf_source && !para.anchors.is_empty() {
                    seen.para_h.insert(bi, (y - shade_top).max(0.0));
                }
                // **段落の後の空き**(前の空きと同じ決め方)
                zen_ato = space_after_mm(para, base);
                y += zen_ato;
                // 画像は段落の下に置く。幅が行長を超えるなら比例で縮める
                for (k, im) in para.images.iter().chain(para.images_new.iter()).enumerate() {
                    // 頭の画像はもう1行目の中に置いてあります(floating ones,
                    // off == usize::MAX, are placed by the paper side); the
                    // ones in the middle of the text stand in their lines. With
                    // a dropped capital the paragraph laid is the rest of it, whose
                    // pictures have moved back by the capital
                    let head_of_rest = para_eff.images.iter().chain(para_eff.images_new.iter()).nth(k).is_some_and(|e| e.off == 0);
                    if im.off == 0 || im.off == usize::MAX || head_of_rest || mid_placed.get(k).copied().unwrap_or(false) {
                        continue;
                    }
                    let scale = if im.w_mm > measure { measure / im.w_mm } else { 1.0 };
                    let (w, h) = (im.w_mm * scale, im.h_mm * scale);
                    oku_gazou(&mut sheet, im, [indent_mm, y - lh_of(para, frame, base, pfont.as_deref(), pitch) * 0.6, w, h]);
                    y += h + frame.line_height_mm * 0.4;
                }
                // 次の段落の頭 = この段落のバイト数 + 改行1つ
                let plen: usize = para.runs.iter().map(|r| r.text.len()).sum::<usize>() + para.hidden_head;
                if para.hidden_head > 0 {
                    for l in sheet.lines[first_line_no..].iter_mut().filter(|l| l.from_body) {
                        let mut cells = std::mem::take(&mut l.cells).into_vec();
                        cells.iter_mut().filter(|c| c.off > 0).for_each(|c| c.off += para.hidden_head);
                        l.byte0 = para_byte0 + cells.iter().map(|c| c.off).min().unwrap_or(0);
                        l.cells = cells.into();
                    }
                }
                if para.is_table_title() {
                    // Not text of the document: no offset, and the caret never enters. The
                    // lines keep a `para0` of their own (not `usize::MAX`, which the pager
                    // reads as "no paragraph"), so that `keep_next` holds them with the table
                    for l in &mut sheet.lines[first_line_no..] {
                        l.from_body = false;
                        l.para0 = usize::MAX - 1;
                    }
                } else {
                    para_byte0 += plen + 1;
                }
                // 節の切れ目。**この段落で節が終わる**ので、次の段落は新しい紙から。
                // 折る側は breaks を見て頁を割り、sect_pages で用紙を引き直す
                if let Some(sb) = &para.sect {
                    if let Some(next) = sect_geo.get(bi + 1).copied() {
                        let here = sect_geo[bi];
                        // **紙の大きさが同じなら、continuous は頁を割らない。**
                        // 段組みを変えるためだけの節がそれで、割ると見た目が変わる。
                        // 大きさが違えば割るしかない — 1枚の紙は1つの大きさしか
                        // 取れないので、continuous でも従えない
                        let same = (here.w_mm - next.w_mm).abs() < 0.01
                            && (here.h_mm - next.h_mm).abs() < 0.01;
                        // The section after this one numbers its pages from here, also
                        // when it goes on in the same page: the number it states is
                        // carried by the first page that starts in it (17.6.12)
                        let hf_next = section_hf_at(doc, bi + 1);
                        let num = NumSect {
                            at: y,
                            start: match &hf_next {
                                Some(h) => h.page_start,
                                // The last section: the body's own `w:sectPr`
                                None => doc.page_start,
                            },
                            fmt: next.page_fmt,
                            new_page: !(sb.continuous && same),
                            page: next,
                        };
                        if !(sb.continuous && same) {
                            if let Some((_, sita)) = ukabu_obi.take() {
                                y = y.max(sita);
                            }
                            drop_break_over_empty(&mut sheet, y);
                            sheet.breaks.push(y);
                            sheet.sect_pages.push((y, next));
                            sheet.sect_hfs.push(section_hf_at(doc, bi + 1));
                            sheet.sect_hf_keys.push(section_hf_key_at(doc, bi + 1));
                            sheet.num_sects.push(NumSect { at: y, ..num });
                        } else {
                            sheet.num_sects.push(num);
                        }
                    }
                }
            }
            Block::Table(table) => {
                // The overlap is measured between paragraphs, so a table
                // ends the run and the next paragraph keeps its own space
                zen_ato = 0.0;
                // 横に字を流していた浮かぶ表の下に出る
                if let Some((soko, _, _)) = yoke.take() {
                    y = y.max(soko);
                }
                if let Some((_, sita)) = ukabu_obi.take() {
                    y = y.max(sita);
                }
                // 浮かぶ表は `w:tblpY` の分だけずらして置く(負なら上へ)
                let y_in = y + table.float_y_mm.unwrap_or(0.0);
                let haba: f32 = table.col_mm.iter().sum();
                let lh = frame.line_height_mm;
                if table.float_y_mm.is_some() && haba > 0.5 && haba < block_measure * 0.85 {
                    // **細い浮かぶ表は横に字を流す。** 表を自分の幅で別に組み、横の
                    // 置き方(`w:tblpXSpec`)の位置へ写す。y は進めない(後ろの段落が
                    // 横に並ぶ)。表の下端を `yoke` に覚え、段落の側が幅を縮める
                    let fr = Frame { measure_mm: haba, line_height_mm: lh, y0_mm: 0.0 };
                    let mut tmp = Sheet::default();
                    let owari = layout_table(table, m, &fr, y_in, &mut tmp, table_no, doc.hyphenate,
                                             &mut note_no, base, doc, pitch, doc.compress_punct, moji,
                                             &mut list_counts);
                    let dx = match table.float_x {
                        Some(FloatX::Right) => block_measure - haba,
                        Some(FloatX::Center) => (block_measure - haba) / 2.0,
                        Some(FloatX::At(x)) => x.min(block_measure - haba),
                        _ => 0.0,
                    }
                    .max(0.0);
                    utsusu(tmp, dx, 0.0, &mut sheet);
                    yoke = Some((owari - BASE_UP_MM, dx, dx + haba));
                } else {
                    // **The table is as wide as its own section's text area.**
                    // A section can set its own margins (`w:pgMar`, ECMA-376
                    // 17.6.11), and a table given a width in percent
                    // (`w:tblW w:type="pct"`, 17.4.64) is measured against
                    // them. Passing the document's frame here made the body
                    // tables of the business plan e22e6b47 7% too wide,
                    // because its first section has 54pt margins and the
                    // body sections 72pt (2026-09-22)
                    let fr = Frame {
                        measure_mm: block_measure,
                        line_height_mm: frame.line_height_mm,
                        y0_mm: frame.y0_mm,
                    };
                    let sita = layout_table(table, m, &fr, y_in, &mut sheet, table_no, doc.hyphenate,
                                            &mut note_no, base, doc, pitch, doc.compress_punct, moji,
                                            &mut list_counts);
                    // A floating table set down from where it is anchored
                    // (`w:tblpY`) takes no room in the flow; the text after it
                    // goes on from here and moves below it when it reaches it
                    if table.float_y_mm.is_some_and(|d| d > 0.5) {
                        ukabu_obi = Some((y_in, sita));
                    } else {
                        y = sita;
                    }
                }
                ukabu = table.float_y_mm.is_some();
                table_no += 1;
            }
        }
    }
    if let Some(mr) = mm {
        close_open!(mr);
    }
    layout_notes(doc, m, frame, &mut sheet);
    sheet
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
    moto: Option<&Document>,
) -> Vec<Line> {
    let _rules = moto.map(crate::font::line_rules);
    if !hf.blocks.is_empty() {
        return layout_hf_blocks(hf, m, pg, page_no, total, footer, base_pt, moto);
    }
    if hf.paragraphs.is_empty() {
        return Vec::new();
    }
    let num = pg.page_fmt.label(page_no);
    let tot = total.to_string();
    let kin_default = KinsokuRules::default();
    let kin = moto.map(|d| &d.kinsoku_rules).unwrap_or(&kin_default);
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
        latin_default(&mut para, moto.and_then(|d| d.font_latin.as_deref()));
        for cells in break_para(&para, m, measure, None, false, &mut NoteCount::default(),
                                base_pt, false, 0.0, false, kin) {
            let w: f32 = cells.iter().map(|c| c.w_mm).sum();
            let slack = (measure - w).max(0.0);
            let hajime = match para.align {
                Align::Left | Align::Justify | Align::Distribute => 0.0,
                Align::Center => slack / 2.0,
                Align::Right => slack,
            };
            let mut x = hajime;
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
            out.push(Line { cells: cells.into(), y_mm: y, from_body: false, x0_mm: hajime, byte0, cell: None,
                            para0: usize::MAX, keep_next: false, keep_lines: false, widow: false, dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head: 0 });
            y += line_height_mm;
        }
    }
    if footer {
        // Measured against the drawn baseline (`y_mm + dip_mm`), the same
        // as the block path
        let last = out.last().map(|l| l.y_mm + l.dip_mm).unwrap_or(0.0);
        let soko = pg.h_mm - pg.footer_mm - size_mm * 0.28;
        for l in &mut out {
            l.y_mm += soko - last;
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
    moto: Option<&Document>,
) -> Vec<Line> {
    let (mut lines, _) = hf_lines_and_cells(hf, m, pg, page_no, total, footer, base_pt, moto);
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
    moto: Option<&Document>,
) -> (Vec<Line>, Vec<crate::doc::CellBox>) {
    if hf.blocks.is_empty() {
        return (layout_hf_with(hf, m, pg, LINE_MM, page_no, total, footer, base_pt, moto), Vec::new());
    }
    let (mut sheet, zure) = hf_blocks_sheet(hf, m, pg, page_no, total, footer, base_pt, moto);
    for l in &mut sheet.lines {
        l.from_body = false;
        l.y_mm += zure;
    }
    for b in &mut sheet.cell_boxes {
        b.top_mm += zure;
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
    moto: Option<&Document>,
) -> Option<Sheet> {
    if hf.blocks.is_empty() {
        return None;
    }
    let (sheet, zure) = hf_blocks_sheet(hf, m, pg, page_no, total, footer, base_pt, moto);
    let mut out = Sheet::default();
    utsusu(sheet, 0.0, zure, &mut out);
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
                r.fmt.itta.asian = pieces[0].1;
                cut.push(r);
            }
            _ => {
                for (t, asian) in pieces {
                    let mut q = r.clone();
                    q.text = t;
                    q.fmt.itta.asian = asian;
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
        if r.font.is_none() && r.fmt.footnote.is_none() && !r.fmt.itta.asian && r.text.chars().count() > 1 {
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
        if r.font.is_none() && !r.text.is_empty() && !r.fmt.itta.asian && !crate::font::east_asian_text(&r.text, false) {
            r.font = Some(latin.to_string());
        }
    }
}

/// **A header or footer part with blocks, made ready to lay out**: a little
/// document of its own, carrying the document's styles and defaults, with
/// the page marks replaced by `num` and `tot`, the styles worn, and the
/// East Asian default kept from ASCII text ([`latin_default`]).
fn hf_little_doc(hf: &HeadFoot, base_pt: f32, moto: Option<&Document>, num: &str, tot: &str) -> Document {
    // The part's paragraphs name the document's styles, so the little
    // document they are laid out in carries them and the document's own
    // defaults (ECMA-376 17.7.2). It had none at all until 2026-09-21, and
    // the footer of Word's invoice template 0644da1f came out 31pt high:
    // `[Company]` at the document's 10pt instead of the `Organization`
    // style's 18pt, and every line 18pt tall instead of the single spacing
    // the `Footer` style asks for
    let mut doc = match moto {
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
    let mut ireru = |p: &mut Paragraph| put_page_numbers(&mut p.runs, num, tot, moto.is_some_and(|d| d.odf_source));
    for b in doc.blocks.iter_mut() {
        match b {
            Block::Para(p) => ireru(p),
            Block::Table(t) => t.for_each_paragraph_mut(&mut ireru),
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
/// are the document's (`moto`)
pub fn layout_text_box(
    blocks: &[Block],
    m: &Metrics,
    inner_w_mm: f32,
    base_pt: f32,
    moto: Option<&Document>,
    num: &str,
    tot: &str,
) -> Sheet {
    let hf = HeadFoot { blocks: blocks.to_vec(), ..Default::default() };
    let mut doc = hf_little_doc(&hf, base_pt, moto, num, tot);
    // LibreOffice does not put the text of a shape or a frame on the grid of the page (MEASURED on
    // 26.8.3.1, 2026-12-26, standard mode: 15.2pt lines of 10.5pt text on a grid of 18pt)
    if let Some(p) = doc.page.as_mut().filter(|_| moto.is_some_and(|d| d.odf_source && !d.odf_grid_squared)) {
        p.line_pitch_pt = 0.0;
    }
    let frame = Frame { measure_mm: inner_w_mm.max(1.0), line_height_mm: LINE_MM, y0_mm: 0.0 };
    layout(&doc, m, &frame)
}

/// A sheet moved by (`dx`, `dy`) mm: what [`layout_text_box`] gives, put in its place on a page
pub fn sheet_moved(tmp: Sheet, dx: f32, dy: f32) -> Sheet {
    let mut out = Sheet::default();
    utsusu(tmp, dx, dy, &mut out);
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
pub fn hf_composed(hf: &HeadFoot, base_pt: f32, moto: &Document) -> HeadFoot {
    let d = hf_little_doc(hf, base_pt, Some(moto), "1", "1");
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
    moto: Option<&Document>,
) -> (Sheet, f32) {
    let odf = moto.is_some_and(|d| d.odf_source);
    let doc = hf_little_doc(hf, base_pt, moto, &pg.page_fmt.label(page_no), &total.to_string());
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
    let zure = if let (true, true, Some(d)) = (footer, odf, moto) {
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
        let sita = out
            .iter()
            .map(|l| l.y_mm + l.dip_mm)
            .fold(f32::NEG_INFINITY, f32::max);
        pg.h_mm - pg.footer_mm - size_mm * 0.28 - sita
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
        let atama = out
            .iter()
            .map(|l| l.y_mm)
            .chain(odf.then_some(0.0))
            .chain(sheet.images.iter().map(|(_, r, _)| r[1] + BASE_UP_MM))
            .chain(sheet.inline_shapes.iter().map(|(_, r, _)| r[1] + BASE_UP_MM))
            .fold(f32::INFINITY, f32::min);
        pg.header_mm + BASE_UP_MM - atama
    };
    (sheet, if zure.is_finite() { zure } else { 0.0 })
}

/// A header or footer with the height of its tables, as they are laid out, in `row_mm`: for
/// [`hf_push_mm`], which adds the heights the rows state (`w:trHeight`, 17.4.80). A row that states
/// none is as tall as its text. `None` when every row states its height
pub fn hf_with_table_heights(hf: &HeadFoot, m: &Metrics, pg: &PageSetup, footer: bool, base_pt: f32, moto: &Document) -> Option<HeadFoot> {
    let open = |t: &Table| (0..t.rows.len()).any(|r| t.row_mm.get(r).is_none_or(|h| *h <= 0.0));
    if !hf.blocks.iter().any(|b| matches!(b, Block::Table(t) if open(t))) {
        return None;
    }
    let (sheet, _) = hf_blocks_sheet(hf, m, pg, 1, 1, footer, base_pt, Some(moto));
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
    let yohaku = if footer { pg.bottom_mm } else { pg.top_mm };
    // **No header, or an empty one, takes no room.** Word sometimes makes
    // room for a header a document does not have (47.4pt in the business
    // plan e22e6b47) and sometimes not, with nothing in the file to tell
    // which. This engine starts the body at the margin; it is our rule, not
    // Word's (decided 2026-09-23, see `an_empty_header_takes_no_room`).
    // A negative (fixed) margin is not pushed by a header either
    if (hf.paragraphs.is_empty() && hf.blocks.is_empty())
        || (if footer { pg.bottom_fixed } else { pg.top_fixed })
    {
        return yohaku;
    }
    let em = crate::font::okuri_em(font).unwrap_or(1.292);
    // **半角だけ(か空)の段落は欧文の書体の行送り**(2026-09-09、Word の PDF で
    // 測った)。裁判所の訴状のフッターは「1」と空の段落で、Word は Century の
    // 14.6pt で 2 行送る(ＭＳ 明朝なら 15.5pt)。1.8pt の差で本文の最後の行が
    // 次の頁へ押されていた
    let em_latin = crate::font::okuri_em(latin).unwrap_or(1.22);
    // **A paragraph is as tall as its spacing before, its line and its
    // spacing after** (`w:spacing`, ECMA-376 17.3.1.33), read from the
    // paragraph and then its style. We counted the line alone. The footer
    // of the business plan e22e6b47 is one `Footer` paragraph that takes
    // 8pt before from `Normal`: 19.15pt tall, not 11.15pt, so its top is
    // 751.25pt down the page and the body has to end above it. We let the
    // text run to 755.1pt, 3.8pt into the footer, where Word sends the
    // paragraph to the next page (2026-09-23)
    let dan = |p: &Paragraph, last: bool| -> f32 {
        let st = style(p.style_id.as_deref());
        let pt = p.runs.iter().filter_map(|r| r.size_pt).fold(0.0f32, f32::max);
        let pt = if pt > 0.0 { pt } else { st.size_pt.unwrap_or(base_pt) };
        let hankaku = p.runs.iter().all(|r| r.text.is_ascii());
        let sizen = pt * if hankaku && latin.is_some() { em_latin } else { em };
        // **ODF: the line's natural height comes from the face the letters are drawn in**
        // (the run's face once the stand-in is applied), the biggest of the runs; the mark of
        // an empty paragraph stands for it
        let sizen = if st.odf {
            let mut nat: Option<f32> = None;
            for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
                let e = crate::font::okuri_em(r.font.as_deref().or(font)).unwrap_or(em);
                let h = r.size_pt.unwrap_or(pt) * e;
                nat = Some(nat.map_or(h, |n: f32| n.max(h)));
            }
            nat.unwrap_or_else(|| {
                let (mf, ms) = p.mark.as_ref().map_or((None, None), |m| (m.font.as_deref(), m.size_pt));
                let e = crate::font::empty_okuri_em(mf.or_else(|| p.runs.first().and_then(|r| r.font.as_deref())).or(font)).unwrap_or(em);
                ms.unwrap_or(pt) * e
            })
        } else {
            sizen
        };
        let gyou = match p.line_pt.or(if p.line_spacing > 0.0 { None } else { st.para.line_pt }) {
            Some((v, true)) => v,
            Some((v, false)) => v.max(sizen),
            None => {
                let bai = if p.line_spacing > 0.0 { p.line_spacing } else { st.para.line_spacing.unwrap_or(1.0) };
                // **ODF: the last line of the part is its natural height** when the proportional
                // spacing is over 100% (below it every line is scaled); the lines before it are scaled (measured in
                // LibreOffice 25.2: one 9pt paragraph at 108% is 10.5pt, two with 6pt after are
                // 27.8pt, two at 150% with 6pt before and after 44.3pt)
                if st.odf && last && bai >= 1.0 { sizen } else { sizen * bai }
            }
        };
            let mae = if p.before_itta || p.space_before_pt > 0.0 {
            p.space_before_pt
        } else {
            st.para.space_before_pt.unwrap_or(0.0)
        };
        let ato = if p.after_itta || p.space_after_pt > 0.0 {
            p.space_after_pt
        } else {
            st.para.space_after_pt.unwrap_or(0.0)
        };
        // **ODF: the space after the last paragraph is counted, and what its line spacing adds, when
        // the file says `HeaderSpacingBelowLastPara`**, as every docx LibreOffice converts does
        // (sw/source/core/layout/flowfrm.cxx, SwFlowFrame::CalcLowerSpace); not otherwise
        let ato = match (st.odf && last, st.odf_below) {
            (true, false) => 0.0,
            (true, true) => {
                let times = p.line_pt.is_none() && st.para.line_pt.is_none();
                let more = if p.line_spacing > 0.0 { p.line_spacing } else { st.para.line_spacing.unwrap_or(1.0) } - 1.0;
                ato + if times { more.max(0.0) * pt * 1.15 } else { 0.0 }
            }
            _ => ato,
        };
        // (Its border and the room inside it are: 1pt each over the footer of a newsletter)
        let border = if st.odf { p.border.top_pt() + if p.border.bottom { p.border.bottom_pt() } else { 0.0 } } else { 0.0 };
        (mae + border + gyou + ato) * PT_TO_MM
    };
    let kyori = if footer { pg.footer_mm } else { pg.header_mm };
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
        let takasa: f32 = hf
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| match b {
                Block::Table(t) => t.row_mm.iter().sum::<f32>(),
                Block::Para(p) => dan(p, i + 1 == n),
            })
            .sum();
            return yohaku.max(kyori + takasa + gap);
    }
    let n = hf.paragraphs.len();
    let takasa: f32 = hf.paragraphs.iter().enumerate().map(|(i, p)| dan(p, i + 1 == n)).sum();
    yohaku.max(kyori + takasa + gap)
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
/// as many columns as `lines` lines need. `migi` is the right indent, `h` the height of a line box.
#[allow(clippy::too_many_arguments)]
fn column_floats(pg: &PageSetup, k: usize, y0: f32, cap0: f32, span: f32, y: f32, pitch: f32, migi: f32, h: f32, lines: f32) -> Vec<crate::wrap::Float> {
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
                ext: [w - migi, widest + 1000.0, a, b.max(a + 0.01)],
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
fn utsusu(tmp: Sheet, dx: f32, dy: f32, sheet: &mut Sheet) {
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
                   mut notes: NoteCount, tsume: bool, moji: f32) -> f32 {
    let moto = table.cell_mar_mm.unwrap_or([CELL_PAD_V, CELL_PAD, CELL_PAD_V, CELL_PAD]);
    let pad: [f32; 4] = match cell.mar_mm {
        Some(mm) => [0, 1, 2, 3].map(|i| if mm[i] == crate::doc::MARGIN_UNSTATED { moto[i] } else { mm[i] }),
        None => moto,
    };
    let mut widest = 0.0f32;
    for para in &cell.paragraphs {
        if para.nested.is_some() || cell.text_dir.is_some_and(|d| d.is_tate()) {
            continue;
        }
        let pbase = doc.style_pt(para.style_id.as_deref()).unwrap_or(base);
        let side = left_mm(para, pbase * PT_TO_MM).max(0.0) + (para.right_twips as f32) * 25.4 / 1440.0;
        for line in break_para(para, m, 1.0e4, None, false, &mut notes, pbase, tsume, moji,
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
    if !on { 0.0 } else if w > 0.0 { w } else { KEISEN_PT }
}

/// **The number of the `n`th (1 based) table inside the cells of table `outer`.** The tables of the
/// body are numbered from 0 and those inside cells from `usize::MAX / 2`: 12 bits for each table
/// they are in, so that no two of a document have one number
pub(crate) fn nested_table_no(outer: usize, n: usize) -> usize {
    const FIRST: usize = usize::MAX / 2;
    let up = if outer >= FIRST { outer - FIRST } else { outer + 1 };
    FIRST + (up.wrapping_mul(4096).wrapping_add(n) & FIRST)
}

pub(super) fn layout_table(table: &Table, m: &Metrics, frame: &Frame, y_in: f32, sheet: &mut Sheet,
                table_no: usize, hyphenate: bool, notes: &mut NoteCount, base: f32,
                doc: &Document, pitch: f32, tsume: bool, moji: f32,
                list_counts: &mut CellCounts) -> f32 {
    // (how many tables its cells had so far)
    let mut nested = 0usize;
    // An odt can say that the lines of its tables do not stand on the line grid
    let off_grid = |c: &Vec<(String, String, String)>| c.iter().any(|(n, _, v)| n == "AdjustTableLineHeightsToGridHeight" && v == "false");
    let pitch = if !crate::font::odf_grid_squared() && doc.odf_compat.as_ref().is_some_and(off_grid) { 0.0 } else { pitch };
    // 列数は「セルの数」ではなく「セルが占める格子の数」
    let ncols = table
        .rows
        .iter()
        .map(|r| r.iter().map(|c| c.span()).sum::<usize>())
        .max()
        .unwrap_or(1)
        .max(1);
    // **表の左のインデント**(docx の `w:tblInd`)。使える幅はその分減ります
    let ind = table.indent_mm.max(-frame.measure_mm * 0.5);
    let haba = (frame.measure_mm - ind).max(10.0);
    // 列幅。指定があればそれを使い、行長に収まらなければ**比例で縮める**
    // (右へ黙ってはみ出すより、比率を守って縮む方が様式の見た目が保たれる)
    // The grid counts as given when it has one entry per column and is not
    // all zero. Word's grids often carry hairline columns (6 to 54 twips)
    // left behind by merges; the Nagoya loan form has four of them. They
    // used to disqualify the whole grid, so every column fell back to an
    // equal share and narrow cells wrapped (2 pages instead of 1)
    let mut widths: Vec<f32> = if table.col_mm.len() == ncols
        && table.col_mm.iter().sum::<f32>() > 0.5
    {
        let total: f32 = table.col_mm.iter().sum();
        // **列幅を固定した表(`w:tblLayout w:type="fixed"`)は縮めません**
        // (2026-09-09、Word の PDF で測った)。Word はその幅のまま右の余白へ
        // はみ出させる。縮めると狭い列で字が折れ、行が増える(横浜市の道路
        // 廃止通知は「※１」の列が 1 字ずつ折れて 1 頁が 3 頁になっていた)
        // **A table that states its own width is not shrunk either**
        // (`w:tblW w:type="dxa"`, ECMA-376 17.4.63). The grid alone is a
        // ratio, but a stated width is what the author asked for, and
        // Word draws it past the margins. The first table of Word's
        // business plan template is 630pt wide on a 504pt text area, and
        // shrinking it broke the title into three lines (2026-09-21)
        if total > haba && !table.fixed_layout && table.width_mm.is_none() {
            let k = haba / total;
            table.col_mm.iter().map(|w| w * k).collect()
        } else {
            table.col_mm.clone()
        }
    } else if table.col_mm.len() == ncols
        && !table.fixed_layout
        && table.width_mm.is_none()
        && table.width_pct.is_none()
    {
        // A grid of zero-width columns only (every `w:gridCol` without `w`)
        // of an autofit table: every column takes its content's width below,
        // as Word sets the circular's name table (2026-10-15). An equal
        // share spread it over the page
        vec![0.0; ncols]
    } else {
        vec![haba / ncols as f32; ncols]
    };
    // **Zero-width grid columns of an autofit table take their content's
    // width.** ECMA-376 Part 1, 17.4.16: a `w:gridCol` without a width has a
    // width of zero, and the grid only gives the initial widths; 17.18.87
    // (AutoFit): a cell may then grow up to its content's maximum width, and
    // the table up to the page width. officework itself writes
    // `<w:gridCol w:w="0"/>` for a column whose width was not set. Word sets
    // such columns as wide as their text; here they stayed at zero and the
    // text stood one letter to a line (the test minutes, 2026-10-12).
    // Only exact zeros are widened: the hairline columns Word leaves behind
    // merges (6 to 54 twips) are real widths and stay as they are
    if !table.fixed_layout
        && table.width_mm.is_none()
        && table.width_pct.is_none()
        && widths.iter().any(|w| *w < 0.01)
    {
        let zero: Vec<bool> = widths.iter().map(|w| *w < 0.01).collect();
        // (first grid column, span, content width) of each cell that has content
        let mut needs: Vec<(usize, usize, f32)> = Vec::new();
        for row in &table.rows {
            let mut gc = 0usize;
            for cell in row {
                let span = cell.span().min(ncols.saturating_sub(gc)).max(1);
                if cell.v_merge != VMerge::Continue {
                    let need = cell_content_mm(cell, table, m, doc, base, *notes, tsume, moji);
                    needs.push((gc, span, need));
                }
                gc += span;
            }
        }
        let room = (haba - widths.iter().sum::<f32>()).max(0.0);
        // Single-span cells first: a zero column takes its widest cell
        let mut want = vec![0.0f32; ncols];
        for &(gc, span, need) in &needs {
            if span == 1 && gc < ncols && zero[gc] {
                want[gc] = want[gc].max(need);
            }
        }
        // Then cells spanning several columns: what they still lack is shared
        // by the zero columns they span
        for &(gc, span, need) in &needs {
            let end = (gc + span).min(ncols);
            let z: Vec<usize> = (gc..end).filter(|&j| zero[j]).collect();
            if span < 2 || z.is_empty() {
                continue;
            }
            let have: f32 = (gc..end).map(|j| if zero[j] { want[j] } else { widths[j] }).sum();
            if need > have {
                let add = (need - have) / z.len() as f32;
                for j in z {
                    want[j] += add;
                }
            }
        }
        // Within the page width: shrink the wanted widths in proportion
        let total: f32 = want.iter().sum();
        let k = if total > room && total > 0.0 { room / total } else { 1.0 };
        for j in 0..ncols {
            if zero[j] {
                widths[j] = want[j] * k;
            }
        }
    }
    // **幅を割合で言う表**(docx の `w:tblW w:type="pct"`)。
    //
    // `w:tblGrid` は LibreOffice が言うとおり比でしかありません
    // (`DomainMapperTableManager`: "the grid is having no units... it is
    // containing only relative values")。割合があれば、比を保ったまま
    // その割合の幅へ伸ばします。python-docx が書く表は grid の合計が
    // 本文の幅より 3% 狭く、読まないとその分だけ細く出ます
    if let Some(pct) = table.width_pct {
        let total: f32 = widths.iter().sum();
        if total > 0.5 {
            // No upper limit: `pct` may pass 100% (ECMA-376 17.18.107), as a
            // `dxa` width may pass the text area. The business plan e22e6b47
            // states 100.28%, and its grid adds up to the same width
            // (2026-09-23)
            let k = (haba * pct / 100.0) / total;
            for w in &mut widths {
                *w *= k;
            }
        }
    }
    // Table alignment (`w:tblPr/w:jc`): a table narrower than the text
    // width is placed at the centre or the right edge. Word's nursing
    // resume template is a 91.76% table centred on the page; its text
    // started 24pt too far left until this was read (2026-09-19)
    //
    // The remainder may be negative, for a table wider than the text
    // area. Word centres that one too, so it hangs over both margins by
    // the same amount (2026-09-21, the business plan template)
    let amari = haba - widths.iter().sum::<f32>();
    let ind = ind + match table.align {
        Some(Align::Center) => amari / 2.0,
        Some(Align::Right) => amari,
        _ => 0.0,
    };
    // 列の左端(累積)。**インデントの分だけ右から始めます**
    let mut xs = vec![ind];
    for w in &widths {
        xs.push(xs.last().unwrap() + w);
    }

    // The table starts where the next line's box would start. A line's box
    // begins BASE_UP_MM above its baseline (that is how paper splits pages),
    // and `y_in` is the baseline the next line would take, so the table's
    // top is `y_in - BASE_UP_MM`: at the top of a page that is the margin
    // itself. Until 2026-09-19 it was `y_in - 0.55 lh`, which put the Nagoya
    // loan form's first rule 1.5pt below Word's
    let mut table_top = y_in - BASE_UP_MM;
    // On a line grid in squared mode the table starts on the grid too (MEASURED on LibreOffice
    // 26.8.3.1, 2026-12-26). `grid_top`: where the grid of this page begins. A table in a cell and
    // one laid on its own have no place on the page yet
    let grid_top = (pitch > 0.0 && crate::font::odf_grid_squared() && frame.y0_mm > 0.0)
        .then(|| sheet.breaks.last().copied().unwrap_or(frame.y0_mm) - BASE_UP_MM);
    if let Some(top) = grid_top {
        table_top = top + odf_grid_start(table_top - top, pitch);
    }

    // 第1走: 各セルを折り、格子の位置と行の高さを決める。
    // 行はセルの文章(段落を \n で繋いだもの)の中のバイト位置を持つ
    struct Laid {
        ci: usize,     // 行の中の何番目のセルか(編集はこの番号で結ぶ)
        gc: usize,     // 占める格子の左端
        span: usize,
        v: VMerge,
        /// 行の字と、セルの中でのバイト位置と、行の高さ(mm)と、横の揃えと、
        /// 字の大きさ(pt)と、1行目の字下げ(mm)と、字を箱の底に置くか
        /// 最後の 2 つは「セルの中で何段落目か」と `w:keepNext` です。
        /// 頁の割り方(1 行だけ残さない・次と離さない)に要ります
        // (cells, byte, height, (alignment, right indent mm), size, left
        // indent mm, (rule, drop, before, after), marker length, paragraph,
        // keep with next)
        lines: Vec<(Vec<Cell>, usize, f32, (Align, f32), f32, f32, (Option<bool>, f32, f32, f32), usize, usize, bool)>,
        x: f32,
        w: f32,
        /// **The cell's own fill** (docx `w:tcPr/w:shd`, or a band of the
        /// table style). A paragraph's own `w:shd` is not this: it paints
        /// only the paragraph, and rides in `line_shade`
        shade: Option<String>,
        /// The band each line of `lines` sits on (docx `w:pPr/w:shd`,
        /// ECMA-376 17.3.1.31), one entry per line
        line_shade: Vec<Option<String>>,
        /// On the line grid of an odt: the baseline of each line below the top of the line (mm)
        /// Whether the line stands on the grid of an odt, and how far below the top of the line
        /// the baseline of an odt's line is
        on_grid: Vec<(bool, Option<(f32, f32, bool)>)>,
        /// セルの中の縦の揃え(docx の `w:tcPr/w:vAlign`)
        valign: book::VAlign,
        /// The cell's text runs top to bottom in columns (`w:textDirection`
        /// tbRl / tbRlV): each entry of `lines` is a column whose height
        /// field is the column's width
        tate: bool,
        /// **このセルの余白**([上, 右, 下, 左] mm)。セル自身の `w:tcMar`、
        /// 無ければ表の `w:tblCellMar`、それも無ければ既定です
        pad: [f32; 4],
        /// 斜線(docx の `w:tcBorders/w:tl2br` と `w:tr2bl`)
        diag: (bool, bool),
        /// **セルの中の表**([`Paragraph::nested`])。(何行目の前に置くか、
        /// セルの幅で組んだ物、高さ mm)。第1走で組んで高さだけ使い、
        /// 第2走で位置をずらして写す
        naka_hyou: Vec<(usize, Sheet, f32)>,
        /// Images: (line index, image, w, h, at the head of that line)
        images: Vec<(usize, InlineImage, f32, f32, bool, Option<(usize, f32)>)>,
        /// Floating drawings: (line index of their paragraph, anchor XML)
        anchors: Vec<(usize, String)>,
    }
    let mut rows_laid: Vec<Vec<Laid>> = Vec::new();
    let mut row_hs: Vec<f32> = Vec::new();

    for (ri_now, row) in table.rows.iter().enumerate() {
        let mut gc = 0usize;
        // **セルごとに高さを足します。** セルの中の段落が別の大きさなら、
        // 行の高さも別です。行の高さはいちばん高いセルで決まります
        // 空の行でも1行ぶんは開けます。表が言う上下の余白はその外側です
        let (pad_t0, pad_b0) = match table.cell_mar_mm {
            Some(m) => (m[0], m[2]),
            None => (CELL_PAD_V, CELL_PAD_V),
        };
        // **床は置きません**(2026-09-09)。前は `frame.line_height_mm`(18pt)を最低の
        // 高さにしていたので、10.5pt の字を 14.6pt のグリッドで組む行(trHeight
        // 16pt)が 19pt になっていた(岐阜労働局の照会書)。空のセルも段落 1 つ分の
        // 高さを持つので、床が無くても行は潰れない
        let mut takasa = pad_t0 + pad_b0;
        // `w:trHeight` (atLeast) is a floor for the cell's content, and the
        // cell margins come on top of it. Measured in Word's PDFs
        // (2026-09-19): the resume's first row, trHeight 165.6pt with
        // 161.5pt of text and 14.4pt margins top and bottom, is 194.3pt
        // (165.6 + 28.8), and the memo's "Re:" row, trHeight 65.25pt with a
        // 28.8pt bottom margin, is 96pt. Before, the floor was compared
        // with content plus margins and both rows came out short
        let iu_row = table.row_mm.get(ri_now).copied().unwrap_or(0.0);
        let mut naka_max = 0.0f32;
        let mut laid: Vec<Laid> = Vec::new();
        for (ci, cell) in row.iter().enumerate() {
            let span = cell.span().min(ncols.saturating_sub(gc)).max(1);
            let x = xs[gc.min(ncols)];
            let w = xs[(gc + span).min(ncols)] - x;
            let mut ls: Vec<(Vec<Cell>, usize, f32, (Align, f32), f32, f32, (Option<bool>, f32, f32, f32), usize, usize, bool)> = Vec::new();
            // The band of each line above (docx `w:pPr/w:shd`), same order
            let mut line_shade: Vec<Option<String>> = Vec::new();
            let mut on_grid: Vec<(bool, Option<(f32, f32, bool)>)> = Vec::new();
            let mut hyou_no: Vec<(usize, Sheet, f32)> = Vec::new();
            // Images of the cell: (line they belong to, image, w, h, at the head)
            let mut gazou: Vec<(usize, InlineImage, f32, f32, bool, Option<(usize, f32)>)> = Vec::new();
            // Floating drawings of the cell: (line of their paragraph, anchor XML)
            let mut ikari: Vec<(usize, String)> = Vec::new();
            // **セルの中の余白**。セル自身の `w:tcMar` が最優先で、次が表の
            // `w:tblCellMar`、どちらも無ければ既定です(2026-09-03)
            // side by side: the cell's own value, else the table's, else the
            // default (a `w:tcMar` names only the sides it changes)
            let moto = table.cell_mar_mm.unwrap_or([CELL_PAD_V, CELL_PAD, CELL_PAD_V, CELL_PAD]);
            let pad: [f32; 4] = match cell.mar_mm {
                Some(m) => [0, 1, 2, 3].map(|i| if m[i] == crate::doc::MARGIN_UNSTATED { moto[i] } else { m[i] }),
                None => moto,
            };
            // A cell whose text runs in vertical columns (ECMA-376 17.18.93
            // `tbRl` / `tbRlV`). Its measure is the column length, the row
            // height less the cell margins, and a line of the break is a column
            let cell_tate = cell.text_dir.is_some_and(|d| d.is_tate());
            // The head of a vertical merge is as long as the rows it covers:
            // the stated heights of the rows below that continue it are added
            let mut span_len = iu_row;
            if cell.v_merge == VMerge::Start {
                for (rj, r) in table.rows.iter().enumerate().skip(ri_now + 1) {
                    let mut g = 0usize;
                    let below = r.iter().find(|c| {
                        let at = g;
                        g += c.span();
                        at == gc
                    });
                    if !below.is_some_and(|c| c.v_merge == VMerge::Continue) {
                        break;
                    }
                    span_len += table.row_mm.get(rj).copied().unwrap_or(0.0);
                }
            }
            // Only an `exact` row bounds the columns. An `atLeast` row grows to
            // its longest column (Word's PDF of the Nagoya emergency contact
            // form, 2026-12-15: a five-character label in a row with a small
            // trHeight stays one column)
            let col_len = if span_len > 0.0 && table.row_exact.get(ri_now).copied().unwrap_or(false) {
                (span_len - pad[0] - pad[2]).max(2.0)
            } else {
                400.0
            };
            // 縦結合の続きは上のセルに呑まれている。中身は組まない
            if cell.v_merge != VMerge::Continue {
                let (pad_l, pad_r) = (pad[3], pad[1]);
                let inner = (w - pad_l - pad_r).max(2.0);
                let mut para0 = 0usize;
                // **セルの中でも箇条書きの印を出します**(2026-08-31)。前は
                // `None` を渡していたので、内閣府の調査票の `○` が8か所
                // 消えていました。番号はセルごとに数え直します
                let mut kazu = 0usize;
                // The space after the paragraph above (mm). Inside a cell
                // the two spaces overlap just as they do in the body
                // ([`space_between_mm`])
                let mut zen_ato = 0.0f32;
                let collapses = doc.odf_collapses_cell_ends();
                for (k_para, para) in cell.paragraphs.iter().enumerate() {
                    // **セルの中の表**(2026-09-09)。セルの内側の幅で組み、高さを
                    // セルの高さに足す。位置は第2走で決まるので、ここでは
                    // 0 を上端にして組んでおき、後でずらす
                    if let Some(naka) = para.nested.as_deref() {
                        // **中の表はセルに合わせて縮めません。** Word は中の表を
                        // 自分の幅(`w:tblW` / `w:tblGrid`)で組み、外側のセルより
                        // 広ければはみ出させる。縮めると列が狭くなって字が折れ、
                        // 行が増える(厚労省の研究報告の ＣＯＩ の表。2026-09-09)
                        let jibun: f32 = naka.col_mm.iter().sum::<f32>() + naka.indent_mm.max(0.0);
                        let fr = Frame {
                            measure_mm: inner.max(jibun),
                            line_height_mm: frame.line_height_mm,
                            y0_mm: 0.0,
                        };
                        let mut tmp = Sheet::default();
                        nested += 1;
                        let no = nested_table_no(table_no, nested);
                        let owari = layout_table(naka, m, &fr, BASE_UP_MM, &mut tmp, no, hyphenate, notes,
                                                 base, doc, pitch, tsume, moji, list_counts);
                        hyou_no.push((ls.len(), tmp, (owari - BASE_UP_MM).max(0.0)));
                        para0 += 1;
                        continue;
                    }
                    let pbase = doc.style_pt(para.style_id.as_deref()).unwrap_or(base);
                    let pfont =
                        doc.style_font(para.style_id.as_deref()).or_else(|| doc.font.clone());
                    // **The end-of-cell mark is left out of the row height**
                    // (`w:hideMark`, ECMA-376 17.4.21): only the printing
                    // characters of the cell decide it, so a paragraph with
                    // nothing in it takes no height, and neither does the
                    // space round it
                    //
                    // Nor does the empty paragraph between a table or a section and the end of its cell in an
                    // odt with `CollapseEmptyCellPara`, unless it has a number, a mark or a drawing
                    // (sw/source/core/layout/calcmove.cxx, SwTextNode::IsCollapse; measured on
                    // LibreOffice 26.8.3.1, 2026-12-26: neither its height nor its spacing counts; on a line grid it takes a
                    // step)
                    let shut = collapses
                        && k_para > 0
                        && k_para + 1 == cell.paragraphs.len()
                        && (cell.paragraphs[k_para - 1].nested.is_some() || para.odf_after_section)
                        && para.list == ListKind::None
                        && para.bookmarks.is_empty()
                        && para.odf_empty_span.is_none();
                    let hide_mark = (cell.hide_mark || shut) && !paragraph_prints(para);
                    let covered = (odf_bare(para) && !cell_tate)
                        .then(|| {
                            let top = y_in - BASE_UP_MM + row_hs.iter().sum::<f32>() + pad[0] + ls.iter().map(|l| l.2).sum::<f32>();
                            [x + pad_l, x + pad_l + inner, top, top + lh_of(para, frame, pbase, pfont.as_deref(), pitch)]
                        })
                        .filter(|at| sheet.covers.over(*at))
                        .map(|_| odf_formatted(para));
                    let para = covered.as_ref().unwrap_or(para);
                    // **縦書きのセル**は 1 字ずつ字の幅で積む(行送りではなく)
                    let tate = cell_tate;
                    // The section's line grid belongs to its own text direction: a
                    // column of a vertical cell is not snapped to it (Word's PDF of
                    // the Yokohama pile report, 2026-12-15: 3.2mm columns for 9pt)
                    let plh = if shut && hide_mark && !tate && on_odf_grid(para, pitch) {
                        pitch * PT_TO_MM
                    } else if hide_mark {
                        0.0
                    } else {
                        lh_of(para, frame, pbase, pfont.as_deref(), if tate { 0.0 } else { pitch })
                    };
                    // **docx の番号(`numId`)は表の中でも文書全体で続きます**(2026-09-09、
                    // Word と並べて見つけた)。前はセルごとに 1 から数え直していたので、
                    // 別のセルの「２ 事業内容」「３ 従業員数」が全部「１」になり、逆に
                    // 別の numId が同じセルに並ぶ法務局の様式は 1,2,3 と続いていた。
                    // AsciiDoc の箇条書き(`list_id` なし)は今までどおりセルごと
                    let mk = match para.list {
                        ListKind::None => None,
                        _ => {
                            let n = match para.list_id {
                                Some(id) => {
                                    let c = list_counts.cells.entry(id).or_insert(0);
                                    *c += 1;
                                    *c - 1
                                }
                                None => {
                                    kazu += 1;
                                    kazu - 1
                                }
                            };
                            match (para.list_preset(), list_def(doc, para)) {
                                (Some((preset, lv)), _) => {
                                    let mut c = vec![0; lv + 1];
                                    c[lv] = n + 1;
                                    preset.mark(&c, lv)
                                }
                                (_, Some((id, def))) => docx_mark(list_counts, para, id, def),
                                _ => para.marker(n),
                            }
                        }
                    };
                    // **セルの中でも段落の前後の空きを数えます**(2026-09-03)。
                    // 前は行送りの合計だけで、`w:spacing` を落としていました。
                    // 内閣府の面談の記録は記入欄が表で、既定のスタイルの
                    // 「段落前 4pt」が行の高さに入らず、元より低い行に
                    // なっていました。空きは最初の行と最後の行に足します
                    let mae = space_between_mm(std::mem::take(&mut zen_ato), space_before_mm(para, pbase), !doc.no_html_auto_space);
                    let ato = space_after_mm(para, pbase);
                    zen_ato = ato;
                    let (mae, ato) = if hide_mark { (0.0, 0.0) } else { (mae, ato) };
                    // **段落のインデント**(`w:ind`)。セルの中でも本文と同じに
                    // 扱います(2026-09-03)。左のインデントは全部の行に、
                    // 1行目の字下げは1行目だけに効きます。
                    //
                    // **2つで1組です。** ぶら下げ(`w:hanging`)は1行目だけを
                    // 左へ戻す書き方で、左のインデントと必ず一緒に書かれます。
                    // 片方だけ効かせると、1行目がセルの外へ出ます
                    let hidari = left_mm(para, pbase * PT_TO_MM);
                    let sagari = first_line_mm(para, pbase);
                    let migi = (para.right_twips as f32) * 25.4 / 1440.0;
                    // A vertical cell breaks at the column length; the left indent
                    // is the offset from the top and the right one from the bottom
                    let inner = if tate { (col_len - hidari - migi).max(2.0) } else { (inner - hidari - migi).max(2.0) };
                    let mk_len = marker_cells(para, m, mk.as_deref(), pbase);
                    let saisho = ls.len();
                    // LibreOffice 25.2.3.2 hangs no punctuation past the end of a line in a
                    // table cell (an odt made by script: 14 full-width letters and a 。 in a
                    // 14.2-letter cell break before the last letter, as the same text does
                    // not in a body paragraph with a right margin, 2026-11-11)
                    let no_hang;
                    let para_br = if doc.odf_source && para.flags.overflow_on() {
                        no_hang = Paragraph { flags: ParaFlags { overflow_punct: Some(false), ..para.flags }, ..para.clone() };
                        &no_hang
                    } else {
                        para
                    };
                    let vbold = tate.then(|| vertical_bold(para_br, pfont.as_deref(), pbase)).flatten();
                    let para_br = vbold.as_ref().unwrap_or(para_br);
                    let mut kore = break_para(para_br, m, inner, mk.as_deref(), hyphenate, notes, pbase, tsume, moji,
                                              doc.wrap_trail_spaces, &doc.kinsoku_rules);
                    // The pictures that stand in the lines of the text
                    let mids = mid_images_by_line(para, &kore);
                    let mut mid_placed = vec![false; para.images.len() + para.images_new.len()];
                    for &(k, _) in mids.iter().flatten() {
                        mid_placed[k] = true;
                    }
                    let saigo = kore.len().saturating_sub(1);
                    let mut line_extra = None;
                    for (k, cs) in kore.drain(..).enumerate() {
                        let b0 = para0 + cs.iter().map(|c| c.off).min().unwrap_or(if k > 0 { para.text_len() } else { 0 });
                        let whole = para;
                        let alone = line_alone(doc, whole, &cs, k);
                        let para = alone.as_ref().unwrap_or(whole);
                        let plh = if alone.is_some() && !hide_mark {
                            lh_of(para, frame, pbase, pfont.as_deref(), if tate { 0.0 } else { pitch })
                        } else {
                            plh
                        };
                        if !tate && !hide_mark {
                            let extra = odf_extra_mm(doc, para, frame, pbase, pfont.as_deref(), pitch);
                            if let (Some(before), Some(l)) = (line_extra.replace(extra), ls.last_mut()) {
                                l.2 += extra - before;
                            }
                        }
                        let pt = cs.first().map(|c: &Cell| c.size_pt).unwrap_or(pbase);
                        let less = if k == saigo && !tate && !hide_mark {
                            let end = cell.paragraphs.last().is_some_and(|p| std::ptr::eq(p, whole));
                            odf_last_line_less(para, frame, pbase, pfont.as_deref(), pitch, end)
                        } else {
                            0.0
                        };
                        let h = plh - less
                            + if k == 0 { mae } else { 0.0 }
                            + if k == saigo { ato } else { 0.0 };
                        // **セルの幅いっぱいに字を配る**(`w:tcFitText`)。
                        // 帳票の項目名で使う書き方です(2026-09-03)
                        let yose = if cell.fit_text { Align::Distribute } else { para.align };
                        // 行の高さを段落が言っている(`atLeast` / `exact`)なら、
                        // 字は箱の底に置きます(下の第2走を見てください)。
                        // 行グリッドの倍率の段落は、切り上げた分の半分だけ下げます
                        // Some(true) = `w:lineRule="exact"`, Some(false) =
                        // `atLeast`, None = the line height is the font's
                        let soko = para.line_pt.map(|(_, kikkari)| kikkari);
                        let sizen = syotai_lh_mm(para, pbase, pfont.as_deref())
                            .unwrap_or(frame.line_height_mm * para_scale(para));
                        let sage = if pitch > 0.0 && para.snaps_to_grid() && soko.is_none() {
                            (grid_up(sizen, pitch) - sizen) / 2.0
                        } else {
                            0.0
                        };
                        line_shade.push(para.shade.clone());
                        let grid = !tate && !hide_mark && on_odf_grid(para, pitch);
                        let sage = if grid { 0.0 } else { sage };
                        // (the same rule as for a line of the body)
                        on_grid.push((grid, (doc.odf_source && !tate && !hide_mark).then(|| {
                            let (size, face) = tallest_face(para, &cs, &pfont)
                                .unwrap_or_else(|| (pt, cs.first().and_then(|c: &Cell| c.font.clone()).or_else(|| pfont.clone())));
                            // (with it the space LibreOffice keeps above the paragraph wherever it
                            // begins or goes on at the head of a page inside a cell, and whether
                            // the line is as high as stated, whatever its letters)
                            let head = if doc.space_at_page_start() { space_before_mm(para, pbase) } else { 0.0 };
                            let stated = para.line_pt.is_some_and(|l| l.1) || para.line_pt.is_none() && para.spacing() < 1.0;
                            (dip_of(para, frame, pbase, face.as_deref(), size, pitch) + BASE_UP_MM, head, stated)
                        })));
                        ls.push((cs, b0, h, (yose, migi), pt, hidari + if k == 0 { sagari } else { 0.0 },
                                 (soko, sage, if k == 0 { mae } else { 0.0 }, if k == saigo { ato } else { 0.0 }),
                                 if k == 0 { mk_len } else { 0 }, para0, para.keep_next == Some(true)));
                    }
                    // Images of the paragraph, as in the body: one at the
                    // head sits in the first line with its bottom on the
                    // baseline and the line grows to it; the others follow
                    // the last line in a line of their own. Cells used to
                    // drop them (2026-09-19, the photo of Word's resume)
                    for (ik, im) in para.images.iter().chain(para.images_new.iter()).enumerate() {
                        if im.off == usize::MAX || mid_placed[ik] {
                            continue; // floating: placed by the paper side; or standing in a line
                        }
                        // At its own size, wider than the cell or not:
                        // Word does not shrink it. The ring photo of Word's
                        // engagement card is 98.2mm wide in a cell 94.6mm
                        // wide inside, and Word draws it at 98.2mm, over the
                        // cell's right edge (2026-10-16). We shrank it to fit
                        let (iw, ih) = (im.w_mm, room_of(im));
                        if im.off == 0 {
                            if let Some(l) = ls.get_mut(saisho) {
                                // The image stands on the baseline: the line's
                                // ascent is the taller of the text's and the
                                // image's, its descent stays the text's
                                // (Word's PDF of the resume: a 0-high connector
                                // leaves the line at the text's height)
                                let pt = l.4;
                                let moji_agari = crate::font::agari_em(pfont.as_deref())
                                    .map(|e| e * pt * PT_TO_MM)
                                    .unwrap_or(l.2 * 0.8);
                                let ue = (ih - moji_agari).max(0.0);
                                if doc.odf_source && l.0.is_empty() && ih > 0.0 && matches!(im.valign, ImgVAlign::Baseline | ImgVAlign::Margins { .. }) {
                                    // A line of a picture alone is the picture's height and no
                                    // more: LibreOffice 25.2.3.2 puts the next paragraph of the
                                    // cell right under a 16.5cm picture, where the line also had
                                    // the descent of its 45pt face (2026-11-11)
                                    let sp = if para.line_pt.is_none() { para.spacing() } else { 1.0 };
                                    let natural = syotai_lh_mm(para, pbase, pfont.as_deref())
                                        .unwrap_or(frame.line_height_mm * para_scale(para));
                                    let high = ih.max(odf_object_floor(doc, natural));
                                    l.2 = odf_picture_line_mm(high, odf_spacing_mm(para, pbase, plh), sp) + l.6.2 + l.6.3;
                                    // (the object stands at the top of a line that is higher)
                                    l.6 = (None, high - ih, l.6.2, l.6.3);
                                } else {
                                    l.2 += ue;
                                    l.6 = (None, l.6.1 + ue, l.6.2, l.6.3);
                                }
                            }
                            gazou.push((saisho, im.clone(), iw, ih, true, None));
                        } else {
                            gazou.push((ls.len(), im.clone(), iw, ih, false, None));
                            line_shade.push(para.shade.clone());
                            on_grid.push((false, None));
                            ls.push((Vec::new(), para0, ih, (para.align, migi), pbase, hidari, (None, 0.0, 0.0, 0.0), 0, para0, para.keep_next == Some(true)));
                        }
                    }
                    // The pictures in the lines: each line grows to the tallest, the
                    // bottom of a picture on the baseline, as for a head picture
                    // (the head picture's growth is already in the line)
                    let all_im: Vec<&InlineImage> = para.images.iter().chain(para.images_new.iter()).collect();
                    for (k, line_mids) in mids.iter().enumerate() {
                        if line_mids.is_empty() {
                            continue;
                        }
                        let head_h = if k == 0 { atama_no_gazou_takasa(para) } else { 0.0 };
                        let mut tops = vec![0.0f32; line_mids.len()];
                        if let Some(l) = ls.get_mut(saisho + k) {
                            let pt = l.4;
                            let moji_agari = crate::font::agari_em(pfont.as_deref())
                                .map(|e| e * pt * PT_TO_MM)
                                .unwrap_or(l.2 * 0.8);
                            let moji_ashi = crate::font::ashi_em(pfont.as_deref())
                                .map(|e| e * pt * PT_TO_MM)
                                .unwrap_or(pt * 0.2 * PT_TO_MM);
                            let (tall, down) = mid_extent(&all_im, line_mids, moji_agari, moji_ashi);
                            for (t, &(i, _)) in tops.iter_mut().zip(line_mids) {
                                *t = all_im[i].valign.top_mm(all_im[i].h_mm, moji_agari, moji_ashi);
                            }
                            let ue = (tall - moji_agari).max(0.0) - (head_h - moji_agari).max(0.0);
                            if ue > 0.0 {
                                l.2 += ue;
                                l.6 = (None, l.6.1 + ue, l.6.2, l.6.3);
                            }
                            // A picture that hangs below the baseline lengthens the line
                            l.2 += (down - moji_ashi).max(0.0);
                        }
                        for (&(i, ci), top) in line_mids.iter().zip(tops) {
                            gazou.push((saisho + k, all_im[i].clone(), all_im[i].w_mm, all_im[i].h_mm, false, Some((ci, top))));
                        }
                    }
                    for a in &para.anchors {
                        ikari.push((saisho, a.clone()));
                    }
                    let plen: usize = para.runs.iter().map(|r| r.text.len()).sum();
                    para0 += plen + 1;
                }
                // **上下の余白もそのセルの高さ**です。セルごとに `w:tcMar` が
                // 違えば、行の高さはいちばん高いセルで決まります
                // A vertical cell is as tall as its longest column and its indents
                let naka: f32 = if cell_tate {
                    ls.iter()
                        .map(|(cs, _, _, (_, migi), _, sagari, ..)| cs.iter().map(|c| c.w_mm).sum::<f32>() + sagari + migi)
                        .fold(0.0f32, f32::max)
                } else {
                    ls.iter().map(|(_, _, h, _, _, _, _, _, _, _)| *h).sum::<f32>()
                        + hyou_no.iter().map(|(_, _, h)| *h).sum::<f32>()
                };
                // **縦に結合したセルの中身は、結合した行の全体に配ります**(2026-09-09、
                // Opus Mac が厚労省の研究費様式で切り分けた)。前は先頭の行に全部
                // 載せていたので、36 段落のセルが先頭の行を 1 頁ぶん高くしていた。
                // 足りない分は下の `nobasu` が最後の行に足す
                if cell.v_merge != VMerge::Start {
                    // (The height an odt states is counted below, [`odf_stated_row`].) A docx's `w:trHeight` is a floor for the content alone
                    takasa = takasa.max(if doc.odf_source { naka + pad[0] + pad[2] } else { naka.max(iu_row) + pad[0] + pad[2] });
                    naka_max = naka_max.max(naka);
                }
            }
            // **The cell's own fill only.** A band the table style paints
            // lands in `cell.shade`. A paragraph's `w:shd` used to be taken
            // from the first paragraph and painted over the whole cell, which
            // Word does not do: it paints the paragraph's own line box
            // (ECMA-376 17.3.1.31). The booklet template's `Heading 1` inside
            // a merged cell showed it, 167pt of green where Word paints 20pt
            // (2026-09-21)
            let shade = cell.shade.clone();
            laid.push(Laid { ci, gc, span, v: cell.v_merge, lines: ls, line_shade, on_grid, x, w, shade,
                             valign: cell.valign, tate: cell_tate, pad,
                             diag: (cell.borders.diag_down, cell.borders.diag_up),
                             naka_hyou: hyou_no, images: gazou, anchors: ikari });
            gc += span;
        }
        // In squared mode the paragraphs of a cell start on the grid of the page, so the row is
        // higher by the steps to it
        if let Some(top) = grid_top {
            let row_top = table_top + row_hs.iter().sum::<f32>();
            for l in laid.iter_mut().filter(|l| l.v != VMerge::Continue && !l.tate && l.naka_hyou.is_empty()) {
                let mut y = row_top + l.pad[0] + odf_row_rule(table, ri_now) - top;
                let mut last = usize::MAX;
                for (line, grid) in l.lines.iter_mut().zip(&l.on_grid) {
                    if grid.0 && line.8 != last {
                        let more = odf_grid_start(y + line.6.2, pitch) - (y + line.6.2);
                        line.6.2 += more;
                        line.2 += more;
                    }
                    last = line.8;
                    y += line.2;
                }
                if l.v == VMerge::None {
                    let high = l.lines.iter().map(|t| t.2).sum::<f32>();
                    takasa = takasa.max(high + l.pad[0] + l.pad[2]);
                    naka_max = naka_max.max(high);
                }
            }
        }
        rows_laid.push(laid);
        // **`w:trHeight` は行の高さの下限です**(2026-09-01 発注者
        // 「表の高さが異なる」)。模型は読んでいたのに、組む所で
        // 中身の高さしか見ていませんでした
        let iu = table.row_mm.get(ri_now).copied().unwrap_or(0.0);
        // **罫線の太さも行の高さに入ります**(2026-09-09、Word の PDF で測った)。
        // Word は行の高さ(指定か中身の高い方)に横の罫線の太さを足して送る。
        // 岐阜労働局の様式で、474 twip(23.7pt)の行の送りは 24.2pt、中身だけ
        // (18pt のグリッド)の行は 18.5pt だった。罫線の太さはまだ持って
        // いないので、Word の既定(sz=4 = 0.5pt)を当てる。横の罫線を引かない
        // 表は足さない
        // The width is the rule actually drawn at the top of this row: the
        // widest `w:tcBorders/w:top` among its cells when the cells say so,
        // the default 0.5pt when the table itself draws the rule, nothing
        // otherwise (2026-09-19, the Nagoya loan form: every border is on the
        // cells, none on the table, and each row was taller than its
        // `w:trHeight` by its top border, 19pt over 31 rows)
        // The edge belongs to two rows: this row's `w:top` and the row
        // above's `w:bottom` both describe it. When they differ, Word draws
        // the heavier one (ECMA-376 17.4.38: the border with the larger
        // width, then the more visible style, wins), so the wider counts
        let cells = &table.rows[ri_now];
        let haba = |side: Option<bool>, pt: f32| -> f32 {
            if side == Some(true) { if pt > 0.0 { pt } else { KEISEN_PT } } else { 0.0 }
        };
        let jibun = cells
            .iter()
            .map(|c| haba(c.borders.top, c.borders.top_pt))
            .chain(ri_now.checked_sub(1).into_iter().flat_map(|r| table.rows[r].iter())
                .map(|c| haba(c.borders.bottom, c.borders.bottom_pt)))
            .fold(0.0f32, f32::max);
        let hyou = if ri_now == 0 { table.borders.top } else { table.borders.inside_h };
        // The table's own width for that edge (`w:tblBorders`), else 0.5pt
        let hyou_pt = table.borders.pt[if ri_now == 0 { 0 } else { 4 }];
        let keisen = if doc.odf_source {
            odf_row_rule(table, ri_now)
        } else if jibun > 0.0 {
            jibun * PT_TO_MM
        } else if hyou && cells.iter().any(|c| c.borders.top.is_none()) {
            (if hyou_pt > 0.0 { hyou_pt } else { KEISEN_PT }) * PT_TO_MM
        } else {
            0.0
        };
        // **`hRule="exact"` の行は固定**です(中身が多くても伸びない。Word は切る)
        let kotei = table.row_exact.get(ri_now).copied().unwrap_or(false) && iu > 0.0;
        // **`w:trHeight` belongs to the row, not to a cell** (ECMA-376
        // 17.4.80). The loop above reads it through the cells, and a cell
        // that starts or continues a vertical merge is skipped there, so a
        // row whose cells all belong to one collapsed to nothing. Rows 1 and
        // 2 of the first table of Word's booklet template 22568a97 are like
        // that, `w:trHeight` 754 and 3780 twips, and everything below them
        // sat 155pt too high (2026-09-21)
        let takasa = if doc.odf_source { takasa } else { takasa.max(iu) };
        // A row with an exact height is that high with its rule: in Word's PDF of the template
        // c7ca83d5 rows of 374 twips (18.7pt) with a 0.5pt rule are 18.69pt apart
        row_hs.push(match kotei {
            true if doc.odf_source => odf_stated_row(table, ri_now),
            true => iu,
            false if doc.odf_source && iu > 0.0 => (takasa + keisen).max(odf_stated_row(table, ri_now)),
            false => takasa + keisen,
        });
        // **高さの指定で決まる行は、頁の境で割らない**(2026-09-09、Word の PDF で
        // 見た)。省力化の事業計画書の「２.」の行(`w:trHeight` 8637 twip、中身は
        // それより低い)を、Word は前の頁に 400pt 余っていても割らずに次の頁へ
        // 送った。中身の方が高い行(指定は下限でしかない)は割る。cantSplit と
        // 同じ印を付けて、頁割りに任せる
        if !kotei && iu > 0.0 && naka_max <= iu {
            if doc.odf_source { &mut sheet.roomy_rows } else { &mut sheet.keep_rows }.push((table_no, ri_now));
        }
        // A row of an odt with a fixed height (`style:row-height`) is never split: LibreOffice
        // (sw/source/core/layout/tabfrm.cxx, SwRowFrame::IsRowSplitAllowed: "Fixed size rows are
        // never allowed to split") sends it whole to the next page, and splits it only when it
        // is taller than the page's print area (SwTabFrame::Split, SetForceRowSplitAllowed)
        if doc.odf_source && (kotei || odf_row_keeps(doc, table, table_no, ri_now)) {
            sheet.keep_rows.push((table_no, ri_now));
        }
    }

    // **縦に結合したセルの中身が、結合した行の合計より高ければ、最後の行を伸ばす**
    // (固定の行は伸ばさない)。Word と同じ配り方です
    {
        let mut nobasu: Vec<(usize, usize, f32)> = Vec::new();
        for (ri, laid) in rows_laid.iter().enumerate() {
            for l in laid.iter().filter(|l| l.v == VMerge::Start) {
                let mut k = ri;
                while let Some(next) = rows_laid.get(k + 1) {
                    let tsuzuku = next
                        .iter()
                        .any(|x| x.gc <= l.gc && l.gc < x.gc + x.span && x.v == VMerge::Continue);
                    if !tsuzuku {
                        break;
                    }
                    k += 1;
                }
                let need: f32 = l.lines.iter().map(|(_, _, h, _, _, _, _, _, _, _)| *h).sum::<f32>()
                    + l.naka_hyou.iter().map(|(_, _, h)| *h).sum::<f32>()
                    + l.pad[0]
                    + l.pad[2];
                if doc.odf_source {
                    // (here the height the rows have to reach)
                    nobasu.push((ri, k, need + odf_row_rule(table, ri)));
                    continue;
                }
                let have: f32 = row_hs[ri..=k].iter().sum();
                nobasu.push((ri, k, (need - have).max(0.0)));
            }
        }
        // In an odt the last row of the merged cell takes all that is missing, and none does when
        // the height of that row is fixed (MEASURED on LibreOffice 26.8.3.1, 2026-12-26)
        if doc.odf_source {
            nobasu.sort_by_key(|n| n.1);
            for (ri, k, need) in nobasu.drain(..) {
                if !table.row_exact.get(k).copied().unwrap_or(false) {
                    row_hs[k] += (need - row_hs[ri..=k].iter().sum::<f32>()).max(0.0);
                }
            }
        }
        // Two merged cells over the same rows both ask for the same room:
        // the larger request is the one to satisfy, not their sum (the
        // Yokohama 0848 form had two such cells over rows 1-2, and the 11pt
        // they needed was added twice). Word spreads the extra evenly over
        // the rows the cell covers, not onto the last row only: in that
        // form both rows came out 18.2pt, from 12.5pt of their own content
        // and a 3-line merged cell of 36.5pt (2026-09-19, Word's PDF)
        let mut moto = row_hs.clone();
        for (ri, k, tarinai) in nobasu {
            if tarinai <= 0.0 {
                continue;
            }
            let yuru: Vec<usize> = (ri..=k)
                .filter(|r| !table.row_exact.get(*r).copied().unwrap_or(false))
                .collect();
            if yuru.is_empty() {
                continue;
            }
            // What this cell still lacks after earlier stretches of the
            // same rows, spread over the rows that may grow
            let ima: f32 = row_hs[ri..=k].iter().sum();
            let moto_sum: f32 = moto[ri..=k].iter().sum();
            let nokori = (tarinai - (ima - moto_sum)).max(0.0);
            let wari = nokori / yuru.len() as f32;
            for r in yuru {
                row_hs[r] += wari;
            }
        }
        moto.clear();
    }

    // 行の上端(累積)
    let mut tops = vec![table_top];
    for h in &row_hs {
        tops.push(tops.last().unwrap() + h);
    }
    // **The bottom edge of the table takes its own width too.** Each row
    // above holds the edge over it; the edge under the last row belongs to
    // no row, so the table grows by it and the rule is drawn in that space,
    // right under the content. Word's letterhead ends its header table with
    // a 4.5pt coloured bottom border (`w:tcBorders/w:bottom w:sz="36"`):
    // Word draws it from the end of the row down and starts the next
    // paragraph under it, where we drew it across the edge and started
    // 4.3pt higher (2026-09-29)
    let soko_w = {
        let haba = |side: Option<bool>, pt: f32| -> f32 {
            if side == Some(true) { if pt > 0.0 { pt } else { KEISEN_PT } } else { 0.0 }
        };
        let last = table.rows.last().map(|r| r.as_slice()).unwrap_or(&[]);
        let jibun = last.iter().map(|c| haba(c.borders.bottom, c.borders.bottom_pt)).fold(0.0f32, f32::max);
        if doc.odf_source {
            odf_row_rule(table, table.rows.len())
        } else if jibun > 0.0 {
            jibun * PT_TO_MM
        } else if table.borders.bottom && last.iter().any(|c| c.borders.bottom.is_none()) {
            (if table.borders.pt[2] > 0.0 { table.borders.pt[2] } else { KEISEN_PT }) * PT_TO_MM
        } else {
            0.0
        }
    };
    let table_bottom = *tops.last().unwrap() + soko_w;

    // 格子の地図(第2走が中身を消費した後も結合の形を見られるように)
    let grid: Vec<Vec<(usize, usize, VMerge)>> = rows_laid
        .iter()
        .map(|r| r.iter().map(|l| (l.gc, l.span, l.v)).collect())
        .collect();
    // row 行で格子 g を覆うセル
    let cover = |row: usize, g: usize| -> Option<(usize, usize, VMerge)> {
        grid.get(row)?.iter().find(|(gc, span, _)| *gc <= g && g < gc + span).copied()
    };
    // 格子の位置から**セルそのもの**を引く。`grid[row]` の並びは
    // `table.rows[row]` の並びと同じなので、位置がそのまま添字です
    let cell_at = |row: usize, g: usize| -> Option<&Cellbox> {
        let i = grid.get(row)?.iter().position(|(gc, span, _)| *gc <= g && g < gc + span)?;
        table.rows.get(row)?.get(i)
    };
    // (ri, gc) から始まる縦結合の高さ: 同じ格子位置で Continue が続く間
    let merged_h = |ri: usize, gc: usize| -> f32 {
        let mut h = row_hs[ri];
        // `row_hs` は行と同じ数(上の走査で1行ごとに1つ積む)
        for (r, rh) in row_hs.iter().enumerate().skip(ri + 1) {
            match cover(r, gc) {
                Some((g0, _, VMerge::Continue)) if g0 == gc => h += rh,
                _ => break,
            }
        }
        h
    };

    // **見出しの行を持つ表**を覚えます。紙が頁をまたぐとき繰り返します
    if table.header_row && !sheet.header_tables.contains(&table_no) {
        sheet.header_tables.push(table_no);
    }
    // **頁の境で割らない行**(`w:cantSplit`)。頁割りが丸ごと次の紙へ送る
    for (ri, keep) in table.row_keep.iter().enumerate() {
        if *keep {
            sheet.keep_rows.push((table_no, ri));
        }
    }
    let first_line = sheet.lines.len();
    // 第2走: 中身と当たり判定(from_body=false。本文の位置合わせに入れない)
    for (ri, laid) in rows_laid.into_iter().enumerate() {
        let row_top = tops[ri];
        for mut l in laid {
            if l.v == VMerge::Continue {
                continue;
            }
            let h = if l.v == VMerge::Start { merged_h(ri, l.gc) } else { row_hs[ri] };
            let x0 = l.x + l.pad[3];
            // **縦の揃え**(docx の `w:tcPr/w:vAlign`)。既定は上です。
            // 前はどのセルも上に置いていたので、「□認められる」の行が
            // セルの頭に張り付いていました(2026-09-01 発注者)
            let pfont2 = doc.font.clone();
            let naka: f32 = l.lines.iter().map(|(_, _, h, _, _, _, _, _, _, _)| *h).sum::<f32>()
                + l.naka_hyou.iter().map(|(_, _, h)| *h).sum::<f32>();
            // An ODF cell (LibreOffice) holds its text below the line above its row and its padding.
            // A docx cell keeps its text at the row's top
            let top_rule = if doc.odf_source { odf_row_rule(table, ri) } else { 0.0 };
            let aki = (h - l.pad[0] - l.pad[2] - naka - top_rule).max(0.0);
            // In a vertical cell the vertical alignment acts across the columns
            let ue = match l.valign {
                _ if l.tate => 0.0,
                book::VAlign::Middle => aki / 2.0,
                book::VAlign::Bottom => aki,
                _ => 0.0,
            };
            // **セルの塗り**(2026-08-27)。段落の背景色は模型に在り、画面は
            // 塗っていたのに、**組む所で落としていた**ので紙と PDF に出て
            // いませんでした。註記の帯も見出しの背景も印刷で消えます。
            // 罫線より先に敷くよう、`fills` は `rules` と別に持ちます。
            // The cell goes down before the paragraph bands inside it, so a
            // band stays on top of it
            if let Some(c) = l.shade.as_deref() {
                sheet.fills.push(([l.x, row_top, l.w, h], c.to_string()));
            }
            let mut yy = row_top + l.pad[0] + ue + top_rule;
            let id = Some((table_no, ri, l.ci));
            let uti = (l.w - l.pad[1] - l.pad[3]).max(0.0);
            let cell_migi = l.x + l.w;
            // セルの中の表を、何行目の前に置くかの順に写す
            let mut hyou_no = l.naka_hyou.into_iter().peekable();
            let gazou = l.images;
            let ikari = l.anchors;
            let n_gyou = l.lines.len();
            // **The band of a paragraph inside a cell** (docx `w:pPr/w:shd`,
            // ECMA-376 17.3.1.31). It covers that paragraph's line boxes, not
            // the cell, so the lines that share a colour are collected and
            // laid down as one rectangle
            let line_shade = l.line_shade;
            let on_grid = l.on_grid;
            let mut obi: Option<(String, f32, f32)> = None;
            // **Vertical text** (`w:textDirection` tbRl / tbRlV): each line is a
            // column, the columns run from the right edge to the left, and each
            // character stands in a line of its own, centred across its column,
            // at its place along the column (measured in Word's PDFs of the
            // certificate templates, 2026-12-15: the paragraph's `w:ind w:left`
            // is the offset from the top, `w:spacing` before and after the gaps
            // at the right and the left, `w:vAlign` moves the whole block across)
            if l.tate {
                let sum_w: f32 = l.lines.iter().map(|t| t.2).sum();
                let free = (uti - sum_w).max(0.0);
                let shift = match l.valign {
                    book::VAlign::Middle => free / 2.0,
                    book::VAlign::Bottom => free,
                    _ => 0.0,
                };
                let mut right = x0 + uti - shift;
                let top = row_top + l.pad[0] + top_rule;
                let col_len = (h - l.pad[0] - l.pad[2] - top_rule).max(0.0);
                for (mut cells, b0, plh, (yose, migi), _pt, sagari, (soko, _, mae, ato), _head, dan, tsugi) in std::mem::take(&mut l.lines) {
                    let left = right - plh;
                    let (box_r, box_l) = (right - mae, left + ato);
                    right = left;
                    if cells.is_empty() || box_l < l.x - 0.01 {
                        continue; // beyond the left edge of the cell: cut
                    }
                    let haba: f32 = cells.iter().map(|c| c.w_mm).sum();
                    let aki = col_len - sagari - migi - haba;
                    let zure = match yose {
                        Align::Center => (aki / 2.0).max(0.0),
                        Align::Right => aki.max(0.0),
                        _ => 0.0,
                    };
                    let gap = if yose == Align::Distribute && cells.len() >= 2 {
                        aki.max(0.0) / (cells.len() - 1) as f32
                    } else {
                        0.0
                    };
                    tsumeru(&mut cells, col_len - sagari - migi, tsume);
                    narabe(&mut cells, top + zure + sagari, gap);
                    let off0 = cells.iter().map(|c| c.off).min().unwrap_or(0);
                    // **Where a glyph stands across its column.** Centred in the column of a
                    // line of its own height. In a column of an exact height the centre of the
                    // glyph is `0.773 * height - 0.325 * size` from the right edge. This is
                    // MEASURED, not derived: fitted on Word for Microsoft 365's PDF of
                    // template-free.jp hyoshojo_tate_a4.docx (2026-12-15; Yu Mincho 17, 22, 28
                    // and 54pt in exact lines of 37.4, 44, 46.2, 64.4 and 99.9pt; all within
                    // 0.3pt). No rule from the font's ascent and descent or from the line box
                    // of `lh_of` was found that fits all five (see docs/design/writer.ja.adoc)
                    let size_mm = cells.first().map_or(0.0, |c| c.size_pt * PT_TO_MM);
                    let mid = if soko == Some(true) {
                        box_r - (0.773 * (box_r - box_l) - 0.325 * size_mm)
                    } else {
                        (box_r + box_l) / 2.0
                    };
                    for mut c in cells {
                        c.ch = vertical_form(c.ch);
                        let em = c.size_pt * PT_TO_MM;
                        let along = c.x_mm;
                        c.x_mm = mid - em / 2.0;
                        let byte0 = b0 + c.off - off0;
                        sheet.lines.push(Line { cells: vec![c].into(), y_mm: along + em * 0.85, from_body: false,
                                                x0_mm: mid - em / 2.0, byte0, cell: id,
                                                para0: dan, keep_next: tsugi, keep_lines: false, widow: true,
                                                dip_mm: 0.0, foot_mm: None, before_mm: 0.0, head: 0 });
                    }
                }
            }
            // (The last line of each paragraph: it is not spread over the width)
            let lasts: Vec<bool> = (0..l.lines.len()).map(|j| l.lines.get(j + 1).is_none_or(|n| n.8 != l.lines[j].8)).collect();
            // **LibreOffice has no widow and orphan control, and no "keep with next", inside the rows
            // of a table that may break** (MEASURED on 26.8.3.1, 2026-12-26); see `odf_row_keeps`.
            // A frame that breaks between pages has the control and does not keep rows
            // (sw/source/core/text/widorp.cxx, WidowsAndOrphans::WidowsAndOrphans)
            let row_keeps = doc.odf_source && odf_row_keeps(doc, table, table_no, ri);
            for (j, (cells, b0, plh, (yose, migi), pt, sagari, (soko, sage, mae, ato), head, dan, tsugi)) in l.lines.into_iter().enumerate() {
                let tsugi = if doc.odf_source { row_keeps } else { tsugi };
                while hyou_no.peek().is_some_and(|(at, _, _)| *at <= j) {
                    let (_, tmp, th) = hyou_no.next().unwrap();
                    utsusu(tmp, x0, yy, sheet);
                    yy += th;
                }
                // The band covers the line boxes and not the space before or
                // after the paragraph: Word paints 19.68pt behind the 16pt
                // `Heading 1` of its booklet template, whose style asks for
                // 12pt on each side (2026-09-21)
                let kono = line_shade.get(j).cloned().flatten();
                let (obi_ue, obi_sita) = (yy + mae, yy + plh - ato);
                match (&mut obi, &kono) {
                    (Some((c, _, sita)), Some(k)) if c == k => *sita = obi_sita,
                    _ => {
                        if let Some((c, ue, sita)) = obi.take() {
                            sheet.fills.push(([x0, ue, uti, sita - ue], c));
                        }
                        obi = kono.clone().map(|c| (c, obi_ue, obi_sita));
                    }
                }
                // **ベースラインは書体の上がりの所**です。LibreOffice と
                // 同じで、行の箱が字より高いぶんは全部ベースラインより上に
                // 置き、下に残るのは書体の足の深さだけです
                // (`sw/source/core/txtnode/fntcache.cxx` の
                // `GetFontAscent = ascent + leading`)。前は箱の高さの
                // 0.8 という割合の決め打ちで、字と下の罫線の間が元の
                // 2.5pt に対して 1.2pt でした(2026-09-01 発注者)。
                //
                // 書体が引けないときと、箱に収まらないときは 0.8 のままです。
                //
                // **段落が行の高さを言っている(`atLeast` / `exact`)なら、字は
                // 箱の底に置きます**(2026-09-09)。OOXML の仕様(ECMA-376
                // §17.3.1.33)の決めで、本文の [`dip_of`] と同じ置き方です。
                // 議事録の表(行 18.15pt、11pt の字)で、Word のベースラインは
                // うちより 5.5pt 下にありました
                let ji = cells.first().and_then(|c| c.font.clone()).or_else(|| pfont2.clone());
                // The box of a first line holds the space before the
                // paragraph above the text, and a last line the space after
                // below it; the baseline is measured from the text's own
                // box. Until 2026-09-19 the space before was left below the
                // text, so a title with 24pt before sat 24pt too high
                // **`w:lineRule="exact"` の行は、箱の 4/5 の所に腰が来ます**
                // (本文の [`dip_of`] と同じ。2026-09-20 に Word の PDF で
                // 測りました)。`atLeast` は今までどおり箱の底からです。
                //
                // **箱は動かしません。** 行の高さは固定なので、頁を割る所が
                // 見る `y_mm` はそのままにして、字の下がり(`dip_mm`)だけで
                // 動かします。本文の段落も同じ形です
                let mut dip = 0.0f32;
                let agari = if let Some(up) = on_grid.get(j).and_then(|g| g.1.map(|d| d.0)) {
                    // (`sage`: how much the pictures of the line pushed the text down)
                    mae + up + sage
                } else if soko.is_some() {
                    let sita = (plh - ato - pt * 0.28 * PT_TO_MM).max(0.0);
                    if soko == Some(true) {
                        dip = ((plh - ato) * 0.8).max(0.0) - sita;
                    }
                    sita
                } else {
                    // **The baseline sits at the font's ascent scaled with
                    // the line**, the same rule the body follows (see
                    // [`dip_of`]). A multiple (`w:lineRule="auto"`) scales
                    // the whole em box, so the ascent keeps its share of the
                    // line's height. The share is the font's own, and the
                    // line box here is the paragraph's height less the space
                    // it keeps above and below. Until 2026-09-22 the cell
                    // took the plain ascent, so a 1.1 line of Word's
                    // business plan e22e6b47 sat 0.9pt high
                    let hako = (plh - mae - ato).max(0.0);
                    // The share of the line the ascent takes. A line taller
                    // than the text keeps the text at the top, so the share
                    // never grows past the font's own (see [`dip_of`])
                    let wari = match (crate::font::agari_em(ji.as_deref()),
                                      crate::font::okuri_em(ji.as_deref())) {
                        (Some(a), Some(z)) if z > 0.0 => {
                            let sizen = pt * z * PT_TO_MM;
                            Some(if hako > sizen && sizen > 0.0 { a * pt * PT_TO_MM / hako } else { a / z })
                        }
                        _ => None,
                    };
                    let ue = match wari {
                        Some(w) if hako > 0.0 => hako * w,
                        // 書体が引けない行は今までどおり箱の 8 割
                        _ => (plh - mae) * 0.8,
                    };
                    ue + sage + mae
                };
                // A line of a picture alone in an ODF cell: the picture stands on the baseline and
                // the line has its height (see the first pass), so the baseline is the line's bottom
                // (less the space after) and the picture's top is the line's top. Without this the
                // baseline took the picture's height on top of the font's ascent, which put the
                // picture 20mm below its line in a cell of 30mm of picture
                let alone = doc.odf_source && cells.is_empty() && gazou.iter().any(|g| g.0 == j && g.4);
                let under = soko.is_none() && on_grid.get(j).and_then(|g| g.1).is_some_and(|d| d.2);
                let agari = if alone && under {
                    // (a spacing under 100%, [`odf_picture_shift_mm`])
                    mae + (plh - mae - ato) * 0.8
                } else if alone {
                    plh - ato - sage
                } else {
                    agari
                };
                let hako_ue = yy;
                yy += agari;
                for (_, a) in ikari.iter().filter(|g| g.0 == j) {
                    sheet.anchors_at.push((a.clone(), x0 + sagari, hako_ue + BASE_UP_MM));
                }
                // Images of this line: a head image ends on the baseline,
                // an image in its own line fills the box from its top
                // (`first_line_mm` already counted the head images as the
                // first line's indent, so they start that much to the left)
                let atama_haba: f32 = gazou.iter().filter(|g| g.0 == j && g.4).map(|g| g.2).sum();
                // The paragraph's alignment places the line (Word's cells
                // follow it too; before 2026-09-01 everything in a cell sat
                // on the left). The head images and the text are aligned as
                // one block, as in the body. The images were placed before
                // the alignment, so the icon of Word's letterhead, alone in a
                // centred cell, sat at the cell's left edge (2026-09-29)
                let haba: f32 = cells.iter().map(|c| c.w_mm).sum::<f32>() + atama_haba;
                // The line is aligned between its indents: the left one
                // (`sagari`, which holds the head images too) and the right
                // one (`w:ind w:right`). The right indent was left out, so a
                // right-aligned line in a cell ran up to the cell's edge;
                // the contact lines of Word's letterhead say `w:right="96"`
                // and sat 4.8pt right of Word's (2026-09-29)
                // (LibreOffice leaves out the spaces that end a line when it places it)
                let ends: f32 = cells.iter().rev().take_while(|c| doc.odf_source && c.ch == ' ').map(|c| c.w_mm).sum();
                let aki = uti - (sagari - atama_haba) - migi - (haba - ends);
                let zure = match yose {
                    Align::Center => (aki / 2.0).max(0.0),
                    Align::Right => aki.max(0.0),
                    _ => 0.0,
                };
                let mut ix = x0 + zure + sagari - atama_haba;
                for (_, im, iw, ih, atama, _) in gazou.iter().filter(|g| g.0 == j && g.5.is_none()) {
                    let top = if *atama { yy - ih } else { yy - agari };
                    put_in_cell(sheet, im, [ix, top + im.valign.margins_mm().0, *iw, im.h_mm], cell_migi);
                    ix += iw;
                }
                // **均等割り付け**(段落の `distribute` と `w:tcFitText`)。
                // 余りを字と字の間に配ります。本文の段落と同じ配り方です
                // (The indents of the paragraph are not part of the room; they were until
                // 2026-12-26, and the last letter ran over the cell's edge)
                let aki = if yose == Align::Distribute && cells.len() >= 2 {
                    aki.max(0.0) / (cells.len() - 1) as f32
                } else {
                    0.0
                };
                let mut cells = cells;
                tsumeru(&mut cells, uti, tsume);
                let avail = uti - sagari - migi;
                let whole = lasts[j] || cells.last().is_some_and(|c| c.ch == '\n');
                let blank: f32 = cells.iter().rev().take_while(|c| matches!(c.ch, ' ' | '\u{3000}' | '\n')).map(|c| c.w_mm).sum();
                let too_long = yose == Align::Justify && crate::font::odf_shrinks() && haba - atama_haba - blank > avail + FIT_EPS_MM;
                if doc.odf_source && (yose == Align::Distribute || yose == Align::Justify && !whole || too_long) {
                    odf_spread(&mut cells, x0 + zure + sagari, avail, too_long, &doc.kinsoku_rules);
                } else {
                    narabe(&mut cells, x0 + zure + sagari, aki);
                }
                // The pictures in this line stand at the right edge of the cell
                // they follow, on the baseline
                {
                    let mut groups: Vec<(usize, Vec<(&InlineImage, f32)>)> = Vec::new();
                    for (_, im, _, _, _, ci) in gazou.iter().filter(|g| g.0 == j && g.5.is_some()) {
                        let (ci, top) = ci.unwrap();
                        match groups.iter_mut().find(|g| g.0 == ci) {
                            Some(g) => g.1.push((im, top)),
                            None => groups.push((ci, vec![(im, top)])),
                        }
                    }
                    for (ci, ims) in groups {
                        let Some(c) = cells.get(ci) else { continue };
                        let total: f32 = ims.iter().map(|(im, _)| im.w_mm).sum();
                        let end = c.x_mm + c.w_mm;
                        let mut ix = if c.w_mm >= total - 0.01 { end - total } else { end };
                        for (im, top) in ims {
                            put_in_cell(sheet, im, [ix, yy + dip + top, im.w_mm, im.h_mm], cell_migi);
                            ix += im.w_mm;
                        }
                    }
                }
                // A line of an odt without a picture keeps its place as a line of the body does: `y_mm`
                // stands `BASE_UP_MM` below its top, whatever its letters
                let (page_head, stated) = on_grid.get(j).and_then(|g| g.1).map_or((0.0, false), |d| (d.1, d.2));
                let (line_y, dip, foot) = if doc.odf_source && gazou.iter().all(|g| g.0 != j) {
                    let y = hako_ue + mae + BASE_UP_MM;
                    (y, yy + dip - y, (stated || cells.is_empty()).then(|| match j {
                        // The first line of a cell has to fit whole for the row to break
                        _ if j == 0 || !cells.is_empty() => hako_ue + plh - ato - y,
                        _ => yy + dip - y + crate::empty_foot_mm(true),
                    }))
                } else {
                    (yy, dip, (alone && under).then(|| hako_ue + plh - ato + l.pad[2] - yy))
                };
                sheet.lines.push(Line { cells: cells.into(), y_mm: line_y, from_body: false,
                                        x0_mm: x0 + zure + sagari, byte0: b0, cell: id,
                                        // **セルの中の段落も、頁の割り方の決めに乗ります**
                                        // (`w:keepNext`、`w:widowControl`)。同じ番号でも
                                        // セルが違えば別の段落なので、見る側は `cell` も
                                        // 突き合わせます
                                        para0: dan, keep_next: tsugi, keep_lines: false, widow: !doc.odf_source || table.float_y_mm.is_some(),
                                        dip_mm: dip, foot_mm: foot, before_mm: page_head, head });
                yy += plh - agari;
            }
            if let Some((c, ue, sita)) = obi.take() {
                sheet.fills.push(([x0, ue, uti, sita - ue], c));
            }
            // 最後の段落より後に置く表
            while hyou_no.peek().is_some_and(|(at, _, _)| *at >= n_gyou) {
                let (_, tmp, th) = hyou_no.next().unwrap();
                utsusu(tmp, x0, yy, sheet);
                yy += th;
            }
            // **セルの斜線**(docx の `w:tcBorders/w:tl2br` と `w:tr2bl`)。
            //
            // 記入しない欄に斜線を引く様式は事務でよく使います。結合の
            // セルでは結合ぜんぶを1つのセルとして引きます(表計算側の
            // `paper::grid` と同じ引き方)。2026-09-03
            if l.diag.0 {
                sheet.rules.push(Rule::new([l.x, row_top, l.x + l.w, row_top + h]));
            }
            if l.diag.1 {
                sheet.rules.push(Rule::new([l.x, row_top + h, l.x + l.w, row_top]));
            }
            // クリックの当たり判定(結合したセルは結合後の大きさで当てる)
            sheet.cell_boxes.push(CellBox {
                table: table_no,
                row: ri,
                col: l.ci,
                x_mm: l.x,
                top_mm: row_top,
                w_mm: l.w,
                h_mm: h,
                // The padding below the text, and the rule at the cell's bottom edge, which
                // takes room inside the cell as well (a cell of an odt is 1mm of padding and
                // 0.5pt of rule below its last line)
                pad_below_mm: l.pad[2]
                    + if doc.odf_source {
                        odf_row_edge(table, ri, true)
                    } else {
                        table.rows.get(ri).and_then(|r| r.get(l.ci)).map_or(0.0, |c| {
                            if c.borders.bottom == Some(true) {
                                (if c.borders.bottom_pt > 0.0 { c.borders.bottom_pt } else { KEISEN_PT }) * PT_TO_MM
                            } else {
                                0.0
                            }
                        })
                    },
                pad_above_mm: l.pad[0] + top_rule,
            });
        }
    }

    // A paragraph with a page break before it starts its row on a new page (`w:pageBreakBefore`,
    // ECMA-376 17.3.1.23). A break that stands alone in the paragraph before the table
    // (`w:br w:type="page"`) is read as one before the first paragraph of the table. A table inside
    // a cell makes no page, and LibreOffice does not break a page in a table of an odt
    if table_no < usize::MAX / 2 && !doc.odf_source && table.float_y_mm.unwrap_or(0.0) >= 0.0 {
        for (ri, row) in table.rows.iter().enumerate() {
            if (ri == 0 && first_line == 0) || !row.iter().any(|c| c.v_merge != VMerge::Continue && c.paragraphs.iter().any(|p| p.page_break_before)) {
                continue;
            }
            // The highest line of the row takes the break
            let at = sheet.lines[first_line..].iter().filter(|l| matches!(l.cell, Some((t, r, _)) if t == table_no && r == ri)).map(|l| l.y_mm).fold(f32::MAX, f32::min);
            if at < f32::MAX && sheet.breaks.last().is_none_or(|b| *b < at - 0.01) {
                sheet.breaks.push(at);
            }
        }
    }

    // 罫線・横: 行の境ごとに、格子を歩いて「引ける区間」を繋いで引く。
    // 縦結合の中を横切る線は引かない
    // `tops` は行より1つ多い(上端に加えて最後の下端を持つ)ので、
    // そのまま歩けば行の境を全部通る
    for (b, &y) in tops.iter().enumerate() {
        // The bottom edge is drawn in the width the table gave it
        let y = if b >= grid.len() { y + soko_w / 2.0 } else { y };
        // **その辺を引く決まりか**(2026-08-30)。docx の `w:tblBorders` に
        // 挙がっていない辺は引きません。前は必ず四方に引いていたので、
        // 下線だけの様式が枠だらけになっていました
        let hiku_yoko = if b == 0 {
            table.borders.top
        } else if b >= grid.len() {
            table.borders.bottom
        } else {
            table.borders.inside_h
        };
        // **桁ごとに決めてから繋ぎます。** セルごとに指定が違う様式
        // (記入欄だけ下線)があるので、先に区間をまとめてしまうと
        // 先頭のセルの指定で塗り潰されます
        let hiku_at = |g: usize| -> bool {
            // 境の下の行が Continue なら、この格子の上に線は引かない
            if b > 0 && b < grid.len()
                && matches!(cover(b, g), Some((_, _, VMerge::Continue)))
            {
                return false;
            }
            // A cell's word wins over the table's. When the bottom of the cell above and the top
            // of the cell below differ and one of them is no border, the other is drawn
            // (ECMA-376 17.4.66, rules 5 and 6), as for the upright lines below
            let ue = b.checked_sub(1).and_then(|r| cell_at(r, g)).and_then(|c| c.borders.bottom);
            let shita = cell_at(b, g).and_then(|c| c.borders.top);
            match (ue, shita) {
                (Some(true), _) | (_, Some(true)) => true,
                (None, None) => hiku_yoko,
                _ => false,
            }
        };
        // **How wide that edge is drawn** (`w:sz`, ECMA-376 17.3.4, in pt).
        // The cell that names the edge names the width too; 0 leaves the
        // 0.5pt an ordinary edge is drawn with. Word's invoice template
        // 0644da1f gives the bottom of its last row `w:sz="18"` (2.25pt)
        // through the `lastRow` band of its table style (2026-09-21)
        let futosa = |g: usize| -> (f32, u8, Option<[u8; 3]>, u8) {
            let dash_of = |c: &Cellbox, side: usize| c.borders.pens[side].filter(|p| !p.is_none()).map_or(0, |p| p.dash());
            let ue = b
                .checked_sub(1)
                .and_then(|r| cell_at(r, g))
                .filter(|c| c.borders.bottom == Some(true))
                .map(|c| (c.borders.bottom_pt, c.borders.bottom_lines, c.borders.bottom_rgb, dash_of(c, 2)));
            let shita = cell_at(b, g)
                .filter(|c| c.borders.top == Some(true))
                .map(|c| (c.borders.top_pt, c.borders.top_lines, c.borders.top_rgb, dash_of(c, 0)));
            // An edge no cell names takes the table's (`w:tblBorders`)
            let hen = if b == 0 { 0 } else if b >= grid.len() { 2 } else { 4 };
            ue.or(shita).unwrap_or((table.borders.pt[hen], table.borders.lines_of(hen), table.borders.rgb[hen], table.borders.dash_of(hen)))
        };
        let mut g = 0usize;
        while g < ncols {
            if !hiku_at(g) {
                g += 1;
                continue;
            }
            let start = g;
            let (pt, hon, rgb, dash) = futosa(g);
            while g < ncols
                && hiku_at(g)
                && (futosa(g).0 - pt).abs() < 0.001
                && futosa(g).2 == rgb
                && futosa(g).3 == dash
            {
                g += 1;
            }
            // **`double` と `triple` は細い線の並びです**(ECMA-376
            // 17.18.2)。`pt` はその全部が占める幅で、1 本ずつに開きます
            sheet
                .rules
                .extend(Rule { at: [xs[start], y, xs[g], y], pt, rgb, dash }.hiraku(hon));
        }
    }
    // 罫線・縦: 行ごとに、結合後のセルの縁に引く(結合の中には引かない)。
    // A cell's own `w:tcBorders` (left / right) wins over the table's rule for
    // that edge, the same way the horizontal rules above take the cell's top
    // and bottom. Until 2026-09-19 only the table's rule was consulted, so a
    // form whose borders are all on the cells (no `w:tblBorders`, as Word
    // writes for many public forms) had no vertical rules at all
    for (ri, row) in grid.iter().enumerate() {
        let (top, bottom) = (tops[ri], tops[ri + 1]);
        // (x, what the cells on either side say about this edge: on or off,
        // colour, width in pt with all the lines, number of lines)
        type Edge = (f32, Option<bool>, Option<[u8; 3]>, f32, u8, u8);
        let mut edges: Vec<Edge> = Vec::new();
        for (gc, span, _) in row {
            let c = cell_at(ri, *gc);
            let b = c.map(|c| c.borders);
            edges.push((
                xs[*gc],
                b.and_then(|b| b.left),
                b.and_then(|b| b.left_rgb),
                b.map_or(0.0, |b| b.left_pt),
                b.map_or(1, |b| b.left_lines),
                b.and_then(|b| b.pens[1]).filter(|p| !p.is_none()).map_or(0, |p| p.dash()),
            ));
            edges.push((
                xs[(gc + span).min(ncols)],
                b.and_then(|b| b.right),
                b.and_then(|b| b.right_rgb),
                b.map_or(0.0, |b| b.right_pt),
                b.map_or(1, |b| b.right_lines),
                b.and_then(|b| b.pens[3]).filter(|p| !p.is_none()).map_or(0, |p| p.dash()),
            ));
        }
        if row.is_empty() {
            edges.push((xs[0], None, None, 0.0, 1, 0));
            edges.push((xs[ncols], None, None, 0.0, 1, 0));
        }
        edges.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        // Two cells share an edge: a line is drawn when either of them asks
        // for one (Word draws the more visible of two conflicting borders)
        let mut merged: Vec<Edge> = Vec::new();
        for (x, say, rgb, pt, lines, dash) in edges {
            match merged.last_mut() {
                Some((lx, lsay, lrgb, lpt, llines, ldash)) if (*lx - x).abs() < 0.01 => {
                    *lsay = match (*lsay, say) {
                        (Some(true), _) | (_, Some(true)) => Some(true),
                        (Some(false), _) | (_, Some(false)) => Some(false),
                        _ => None,
                    };
                    *lrgb = lrgb.or(rgb);
                    // The wider of the two is the more visible
                    if pt > *lpt {
                        *lpt = pt;
                        *llines = lines;
                        *ldash = dash;
                    }
                }
                _ => merged.push((x, say, rgb, pt, lines, dash)),
            }
        }
        for (x, say, rgb, wpt, lines, dash) in merged {
            // 左端・右端・その間で、引く決まりが違います
            let hen = if (x - xs[0]).abs() < 0.01 {
                1
            } else if (x - xs[ncols]).abs() < 0.01 {
                3
            } else {
                5
            };
            let hiku_hyou = [table.borders.left, table.borders.right, table.borders.inside_v][(hen - 1) / 2];
            if say.unwrap_or(hiku_hyou) {
                // A side no cell names takes the table's width and colour; a
                // side a cell names takes the cell's (`w:sz` of `w:left` and
                // `w:right`, ECMA-376 17.4.67), 0 being the ordinary width
                let (pt, rgb, lines, dash) = if say.is_none() {
                    (table.borders.pt[hen], rgb.or(table.borders.rgb[hen]), table.borders.lines_of(hen), table.borders.dash_of(hen))
                } else {
                    (wpt, rgb, lines, dash)
                };
                // `double` and `triple` are a row of thin lines side by side
                sheet.rules.extend(Rule { at: [x, top, x, bottom], pt, rgb, dash }.hiraku(lines));
            }
        }
    }
    // The next line's baseline: its box starts at the table's bottom, so the
    // baseline is BASE_UP_MM below it (2026-09-19; `+ lh` before, which
    // left a full line's pitch between the last rule and the next text, 9pt
    // more than Word on the Yokohama 0908 form)
    table_bottom + BASE_UP_MM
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
mod kaigyou_tests {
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
