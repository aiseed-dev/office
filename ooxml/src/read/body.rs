//! Reading the body of a docx (`document.xml`, a header, a footer or the text of a note) into
//! blocks: the state between the elements, and what each element does with it

use quick_xml::events::BytesEnd;

use super::*;

/// What the other parts of the file say, and the text of the part itself
pub(super) struct Given<'a> {
    pub xml: &'a str,
    /// The hash of the part ([`verbatim_src`])
    pub pkg: u64,
    pub media: &'a std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    pub cmts: &'a std::collections::BTreeMap<String, Comment>,
    pub targets: &'a std::collections::BTreeMap<String, String>,
    pub shirushi: &'a Marks,
    pub sagari: &'a std::collections::BTreeMap<(u32, u8), (i32, i32, bool)>,
}

/// The state of the reading: what is open, and what was read for the cell, the paragraph and the
/// run that are open
#[derive(Default)]
pub(super) struct BodyReader {
    pub doc: Document,
    pub rep: Report,
    stack: Vec<TblBuild>,
    /// Where the `w:p` being read begins, and the hash of the part ([`verbatim_src`])
    p_src_start: Option<usize>,
    para: Option<Vec<Run>>,
    /// 行の頭と尻の空の格子(w:trPr の gridBefore / gridAfter)
    row_grid_before: u8,
    row_grid_after: u8,
    /// いま読んでいるセルの結合(w:tcPr の gridSpan / vMerge)
    cell_span: u8,
    cell_vmerge: VMerge,
    /// セルの縦位置。**docx の既定は上揃え**(表計算の既定の下揃えとは違う)
    /// `None` until the cell states `w:vAlign`, so a table style's band can
    /// give it one (ECMA-376 17.7.6)
    cell_valign: Option<book::VAlign>,
    /// **セルの塗り**(`w:tcPr` の中の `w:shd w:fill`)。段落の塗りとは別です
    /// The cell's own `w:tcPr/w:shd`: `None` when it states none, `Some(None)`
    /// when it states no fill (`w:fill="auto"`), which a table style's band
    /// must not paint over (ECMA-376 17.4.33, 17.7.2)
    cell_shade: Option<Option<String>>,
    cell_shade_kept: Option<Box<typeset::KeptAttrs>>,
    in_tcpr: bool,
    /// **罫線の辺の名前は余白にも出ます**(w:tcMar の w:top など)。
    /// どの囲みの中に居るかを覚えてから読みます(2026-08-30)
    in_tbl_borders: bool,
    in_tc_borders: bool,
    cell_borders: typeset::CellBorders,
    /// **セルだけの余白**(`w:tcPr/w:tcMar`。mm。上右下左)。
    /// 罫線と同じ辺の名前で来るので、どの囲みの中かを覚えて読みます
    in_tc_mar: bool,
    in_tbl_cell_mar: bool,
    cell_mar: Option<[f32; 4]>,
    /// セルの幅いっぱいに字を配るか(`w:tcPr/w:tcFitText`)
    cell_fit: bool,
    /// 行の高さ(twip)。w:trPr の w:trHeight
    row_twips: Option<u32>,
    /// w:trHeight の hRule="exact"
    row_exact: bool,
    /// w:trPr の w:cantSplit
    row_keep: bool,
    /// その行が見出しの行か(`w:trPr/w:tblHeader`)
    row_header: bool,
    /// **無指定は None のまま持つ。** ここで数を入れると、往復で
    /// 「10.5pt 指定」が焼き付く(2026-08-13、本家 python-docx で発覚)
    size_pt: Option<f32>,
    /// Run properties of the paragraph mark (`w:pPr/w:rPr`): the height of
    /// an empty paragraph comes from them (ECMA-376 17.3.1.29)
    mark_pt: Option<f32>,
    mark_font: Option<String>,
    /// The look of the paragraph mark: an empty paragraph has it, for its list number and for what
    /// is typed there
    mark_fmt: CharFormat,
    /// **書体は文書の設定**。docx が w:rFonts で持っているものを捨てない
    font: Option<String>,
    /// 和文の書体・欧文の書体・「半角も和文で」の印(rFonts)
    font_ea: Option<String>,
    font_latin: Option<String>,
    hint_ea: bool,
    /// 文字の書式(w:rPr)と段落の揃え(w:jc)。読んで捨てると開き直したとき消える
    fmt: CharFormat,
    align: Align,
    align_itta: bool,
    tab_stops: Vec<typeset::TabStop>,
    tab_clears: Vec<i32>,
    frame_pr: Option<String>,
    /// `w:pPr/w:cnfStyle` as written (17.3.1.8)
    cnf_style: Option<String>,
    /// A text effect of the run properties that is open (`w14:textOutline` ...): where it began
    w14_open: Option<(usize, String)>,
    ind_chars: Option<Box<typeset::IndChars>>,
    /// 箇条書き・インデント・行間(w:numPr / w:ind / w:spacing)
    list: ListKind,
    /// 文書が決めた箇条書きの印(numbering.xml の w:lvlText)
    list_text: Option<String>,
    indent: u8,
    /// w:ind の firstLine(正)/ hanging(負)。twip のまま持つ
    first_line: i32,
    first_line_chars: Option<f32>,
    /// w:ind の left。段数と違って丸めない(2026-08-30)
    left_twips: i32,
    /// w:ind の right
    right_twips: i32,
    /// w:numPr の numId(番号の続き具合を決める)
    list_id: Option<u32>,
    /// `w:numId w:val="0"`: the paragraph removes its style's numbering
    list_off: bool,
    /// w:lvl の w:suff が space か nothing
    list_no_tab: bool,
    /// w:lvl の w:rPr の w:color(印だけの色)
    list_color: Option<String>,
    /// and its w:sz
    list_size_pt: Option<f32>,
    /// w:lvlJc
    list_jc: f32,
    /// w:numFmt(番号の形)
    list_fmt: Option<typeset::ListNumFmt>,
    line_spacing: f32,
    line_itta: bool,
    line_pt: Option<(f32, bool)>,
    /// w:pPr's w:snapToGrid: Some(true) for w:val="0"
    no_grid: Option<bool>,
    /// w:pPr's w:autoSpaceDE / w:autoSpaceDN (None: not said)
    auto_space_de: Option<bool>,
    auto_space_dn: Option<bool>,
    /// w:pPr's w:kinsoku, w:wordWrap, w:overflowPunct, w:topLinePunct and w:bidi
    pflags: typeset::ParaFlags,
    /// 段落自身が w:ind を言ったか
    ind_itta: bool,
    space_before_pt: f32,
    space_after_pt: f32,
    auto_before: Option<bool>,
    auto_after: Option<bool>,
    before_itta: bool,
    after_itta: bool,
    page_break_before: bool,
    /// A column break (`w:br w:type="column"`): at the head of a paragraph it starts that paragraph
    /// in the next column; later in a paragraph it starts the next one there
    column_break_before: bool,
    column_break_next: bool,
    keep_next: Option<bool>,
    keep_lines: Option<bool>,
    contextual: Option<bool>,
    widow_control: Option<bool>,
    /// 次の段落を新しい紙から始めるか(run の中の `<w:br w:type="page"/>`)
    tsugi_kaipeji: bool,
    /// この段落の頭の `w:br` で改ページを立てたか(段落が空のままなら次へ回す)
    br_kara: bool,
    /// 段落の背景色(w:shd)と囲み枠(w:pBdr)
    shade: Option<String>,
    boxed: bool,
    in_pbdr: bool,
    para_border: typeset::ParaBorder,
    /// 段落の役割(w:pStyle / w:outlineLvl)
    pstyle: ParaStyle,
    pstyle_id: Option<String>,
    /// リストの深さ(w:ilvl)。w:ind が無い文書ではこれがインデントになる
    ilvl: u8,
    /// The paragraph states `w:numPr/w:ilvl`
    ilvl_seen: bool,
    /// この段落に付いたコメント(commentReference を解決したもの)
    para_comments: Vec<Comment>,
    /// The ids of `para_comments`: the comments of a paragraph keep the order of comments.xml, not
    /// the order of their references (a reply that is nested in its parent is referenced first)
    para_cmt_ids: Vec<(u64, usize)>,
    /// Where the ranges of the comments that start and end in this paragraph do (bytes of its text)
    cmt_starts: std::collections::HashMap<String, usize>,
    cmt_ends: std::collections::HashMap<String, usize>,
    /// The bookmark marks of this paragraph, and the ones that sit between blocks
    /// and wait for the block after them ([`place_mark`])
    para_marks: Vec<typeset::BookmarkMark>,
    pending_marks: Vec<typeset::BookmarkMark>,
    /// The marks of the paragraph that holds a drop cap, until it joins the next one
    pending_cap_marks: Vec<typeset::BookmarkMark>,
    /// ドロップキャップ。Word は「枠の段落(頭の1字)+本文の段落」に割るので、
    /// 枠の段落を控えて次の段落の頭に合流させる
    dropcap: bool,
    pending_cap: Option<Vec<Run>>,
    /// 読めなかった要素の原文(画像など)。段落ごとに集めて持ち越す
    anchors: Vec<String>,
    anchor_offs: std::collections::HashMap<String, usize>,
    /// この段落で終わる節(w:pPr の中の w:sectPr)。段落を閉じるとき渡す
    para_sect: Option<typeset::SectionBreak>,
    /// 表示できる画像(r:embed と wp:extent が読めたもの)
    images: Vec<typeset::InlineImage>,
    /// 原本の root が宣言している名前空間。持ち越す原文の接頭辞をこれで包む
    ns_decls: std::collections::BTreeMap<String, String>,
    in_ppr: bool,
    in_tblpr: bool,
    /// 記入欄(w:sdt)。sdtPr を読んで控え、sdtContent の中の run に付ける
    sdt_depth: usize,
    in_sdtpr: bool,
    sdt_now: Option<typeset::Sdt>,
    sdt_cur: Option<Box<typeset::Sdt>>,
    /// The content controls that are open, outermost first, with what each one wrote in its
    /// `w:sdtPr` and `w:sdtEndPr`, and the control kept for the file once its content starts
    /// (a control inside a paragraph only)
    sdt_frames: Vec<SdtFrame>,
    sdt_uid: u32,
    /// The content controls that hold whole paragraphs and wait for the next paragraph to carry them
    pending_sdt_open: Vec<std::sync::Arc<typeset::SdtRaw>>,
    /// The controls of whole cells and rows that wait for the next cell
    pending_cell_sdt: Vec<std::sync::Arc<typeset::SdtRaw>>,
    in_text: bool,
    in_rpr: bool,
    /// The run's own `w:rPr` as written (ECMA-376 17.3.2.28), put back around a drawing the run holds
    rpr_from: usize,
    rpr_depth: usize,
    run_rpr_xml: String,
    /// Inside a `w:rPrChange` or `w:pPrChange` of a paragraph: its inner properties are not the mark's
    in_mark_chg: bool,
    /// Tracked changes (ECMA-376 17.13.5). The insertion (`w:ins`, `w:moveTo`)
    /// the runs being read are in; what came before it, for each open element
    /// (`None` for an element that holds no runs); the changes of the
    /// paragraph that are not in its runs; and the contexts that tell where a
    /// revision element belongs
    cur_ins: Option<std::sync::Arc<typeset::Revision>>,
    ins_stack: Vec<Option<Option<std::sync::Arc<typeset::Revision>>>>,
    para_rev: typeset::ParaRev,
    in_numpr: bool,
    in_trpr: bool,
    cur_link: Option<String>,
    /// The rest of the enclosing `w:hyperlink` (ECMA-376 17.16.22)
    cur_link_attrs: Option<Box<typeset::LinkAttrs>>,
    cur: String,
    /// フィールド(w:fldChar / w:instrText)。PAGE は印、REF は参照の run になる
    in_instr: bool,
    /// The fields (ECMA-376 17.16.18, 17.16.19): the ones that are open, and
    /// the marks of the paragraph being read. **Inside a `TOC` field's result**
    /// (17.16.5.68) Word works the field out again when it prints, so the
    /// paragraphs in there are marked and the character style their runs name
    /// is left out of the layout ([`typeset::Paragraph::toc`])
    fr: super::super::fieldread::FieldReader,
    para_fields: Vec<typeset::FieldMark>,
    pending_cap_fields: Vec<typeset::FieldMark>,
    /// Where the event before this one ended (to cut the original text)
    pub last_pos: usize,
}

impl BodyReader {
    /// The end of the part: what still waits for a next paragraph is put in
    pub fn finish(&mut self) {
        // 枠の段落だけで終わった文書。段落として残す(黙って捨てない)
        if let Some(cap) = self.pending_cap.take() {
            self.doc.push_para(Paragraph {
                dropcap: true,
                line_spacing: 1.0,
                runs: cap,
                bookmarks: std::mem::take(&mut self.pending_cap_marks),
                ..Default::default()
            });
        }
        // Marks left between blocks at the end go after the last block
        if !self.pending_marks.is_empty() {
            match self.doc.blocks.last_mut() {
                Some(Block::Para(p)) => {
                    pending_to_last(std::slice::from_mut(p), &mut self.pending_marks)
                }
                Some(Block::Table(t)) => {
                    t.marks.extend(self.pending_marks.drain(..).map(|mark| typeset::TableMark {
                        at: typeset::TableAt::After,
                        mark,
                    }));
                }
                None => self.pending_marks.clear(),
            }
        }
    }

    /// An element begins
    pub fn start(&mut self, g: &Given<'_>, r: &mut Reader<&[u8]>, e: BytesStart<'_>, start_pos: usize) {
        let n = local(e.name().as_ref()).to_vec();
        if self.in_rpr && !self.in_mark_chg && self.w14_open.is_none() {
            let q = String::from_utf8_lossy(e.name().as_ref()).to_string();
            if w14_text_effect(&q) {
                self.w14_open = Some((start_pos, q));
            }
        }
        if let Some(b) = self.stack.last_mut() {
            table_extras(&e, &n, b, self.in_tblpr, self.in_tcpr, self.in_trpr);
        }
        para_run_extras(&e, &n, &mut self.pflags, &mut self.fmt, self.in_ppr, self.in_rpr);
        if self.in_ppr && !self.in_rpr && !self.in_mark_chg && n.as_slice() == b"cnfStyle" {
            self.cnf_style = Some(element_as_written(&e));
        }
        if self.in_ppr && matches!(n.as_slice(), b"rPrChange" | b"pPrChange") {
            self.in_mark_chg = true;
        }
        if self.in_ppr && self.in_rpr && !self.in_mark_chg && self.w14_open.is_none() {
            keep_mark_rpr(&e, &n, &mut self.para_rev);
        }
        match n.as_slice() {
            // hdr / ftr はヘッダー・フッターの部品を読むときの root
            b"document" | b"hdr" | b"ftr" => {
                // root の xmlns:* を控える(画像の原文の接頭辞に要る)
                for a in e.attributes().flatten() {
                    let k = String::from_utf8_lossy(a.key.as_ref()).to_string();
                    if let Some(pfx) = k.strip_prefix("xmlns:") {
                        if let Ok(v) = a.unescape_value() {
                            self.ns_decls.insert(pfx.to_string(), v.to_string());
                        }
                    }
                }
            }
            b"tbl" => self.start_table(start_pos),
            b"tblBorders" => {
                self.in_tbl_borders = true;
            }
            b"tcPr" => self.in_tcpr = true,
            b"tcBorders" => self.in_tc_borders = true,
            // **余白の子は罫線と同じ辺の名前**(`w:top` など)なので、
            // どの囲みの中に居るかを覚えます(2026-09-03)
            b"tcMar" => self.in_tc_mar = true,
            b"tblCellMar" if self.in_tblpr => self.in_tbl_cell_mar = true,
            // **セルの塗り。** 段落の `w:shd` と名前が同じなので、
            // `w:tcPr` の中に居るかどうかで見分けます(2026-09-03)
            b"shd" if self.in_tcpr => {
                self.cell_shade = Some(attr(&e, "fill")
                    .filter(|v| !v.is_empty() && v != "auto"));
                self.cell_shade_kept = kept_shd(&e, self.cell_shade.clone().flatten());
            }
            b"gridCol" => if let Some(b) = self.stack.last_mut() {
                // ECMA-376 Part 1, 17.4.16: an omitted `w` is a width
                // of zero. Skipping it lost the whole grid, and an
                // autofit table spread over the page instead of
                // taking its content's width (the circular's name
                // table, 2026-10-15)
                match attr(&e, "w") {
                    None => b.col_mm.push(0.0),
                    Some(v) => if let Ok(w) = v.parse::<f32>() {
                        b.col_mm.push(twip_mm(w));
                    },
                }
            },
            b"tr" => if let Some(b) = self.stack.last_mut() {
                b.row.clear();
                b.tc_no = 0;
                b.in_row = true;
                b.row_x = RowX::default();
                self.row_grid_before = 0;
                self.row_grid_after = 0;
            },
            b"tc" => if let Some(b) = self.stack.last_mut() {
                b.cell.clear();
                b.cell_no = b.tc_no;
                b.tc_no += 1;
                b.in_cell = true;
                b.cell_x = CellX::default();
                self.cell_span = 0;
                self.cell_vmerge = VMerge::None;
            },
            b"p" => self.start_para(start_pos),
            b"rPr" => {
                if !self.in_ppr {
                    if self.rpr_depth == 0 {
                        self.rpr_from = start_pos;
                    }
                    self.rpr_depth += 1;
                }
                self.in_rpr = true;
                self.fmt = CharFormat {
                    sdt: self.sdt_cur.clone(),
                    sdt_raw: cur_sdt_raw(&self.sdt_frames),
                    link: self.cur_link.clone(),
                    link_attrs: self.cur_link_attrs.clone(),
                    rev: self.cur_ins.clone(),
                    ..Default::default()
                };
            }
            b"pPr" => self.in_ppr = true,
            b"numPr" => self.in_numpr = true,
            b"trPr" => self.in_trpr = true,
            b"tblPr" => self.in_tblpr = true,
            // リンク。**外部の的(URL)は関係から解く** — 解けない
            // 内部リンク(しおりへ)は今は持たない(字は残る)
            b"hyperlink" => {
                self.cur_link = attr(&e, "id").and_then(|id| g.targets.get(&id).cloned());
                self.cur_link_attrs = link_attrs(&e);
            }
            // A bookmark written as a start tag and an end tag
            b"bookmarkStart" | b"bookmarkEnd" => {
                if let Some(m) = bookmark_mark(&e, n.as_slice() == b"bookmarkStart") {
                    place_mark(m, &self.para, &mut self.para_marks, &mut self.pending_marks, &mut self.stack);
                }
            }
            // A non-breaking hyphen is an element (ECMA-376 17.3.3.18), read as U+2011
            // A symbol of a font (`w:sym`, 17.3.3.30): the character `w:char` in the font `w:font`
            b"sym" if !self.in_ppr && !self.in_rpr => if let Some(p) = self.para.as_mut() {
                let ch = attr(&e, "char").and_then(|h| u32::from_str_radix(h.trim(), 16).ok()).and_then(char::from_u32);
                if let (Some(ch), Some(face)) = (ch, attr(&e, "font").filter(|f| !f.is_empty())) {
                    let mut f = self.fmt.clone();
                    f.sym_font = Some(face.clone());
                    p.push(Run { text: ch.to_string(), size_pt: self.size_pt, font: Some(face), fmt: f });
                }
            },
            b"noBreakHyphen" if !self.in_ppr && !self.in_rpr => if let Some(p) = self.para.as_mut() {
                p.push(Run { text: "\u{2011}".into(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() }) },
            b"sz" if self.in_rpr => {
                if let Some(v) = attr(&e, "val") {
                    if let Ok(h) = v.parse::<f32>() {
                        self.size_pt = Some(h / 2.0);
                        // the paragraph mark's own size (`w:pPr/w:rPr`)
                        if self.in_ppr { self.mark_pt = self.size_pt; }
                    }
                }
            }
            // 日本語の書体は eastAsia に入る。ascii しか見ないと明朝が消える
            b"rFonts" if self.in_rpr => {
                // **和文の書体と欧文の書体は別です**(2026-09-09)。前は
                // eastAsia → ascii → hAnsi の順に1つ取っていたので、
                // `w:hAnsi="Times New Roman"` だけの run の和文を Times で
                // 測り、全角空白が半分の幅になっていた(岐阜労働局の様式)。
                // `w:hint="eastAsia"` は「半角も和文の書体で」の印
                self.font_ea = attr(&e, "eastAsia").filter(|s| !s.is_empty());
                self.font_latin = attr(&e, "ascii")
                    .or_else(|| attr(&e, "hAnsi"))
                    .filter(|s| !s.is_empty());
                self.hint_ea = attr(&e, "hint").as_deref() == Some("eastAsia");
                // ASCII text takes `w:ascii` only (17.3.2.26); a run with the hint and with
                // `w:hAnsi` alone has no face of its own for it
                if self.hint_ea && self.font_ea.is_none() && attr(&e, "ascii").filter(|s| !s.is_empty()).is_none() {
                    self.font_latin = None;
                }
                self.fmt.hint_ea = self.hint_ea;
                self.fmt.fonts_kept = kept_attrs(&e, RFONTS_ATTRS, None);
                if let Some(c) = attr(&e, "cs").filter(|s| !s.is_empty()) {
                    self.fmt.cs.get_or_insert_with(Default::default).font = Some(c);
                }
                self.font = erabu_font("", &self.font_ea, &self.font_latin, self.hint_ea);
                if self.in_ppr { self.mark_font = self.font.clone(); }
            }
            // w:val="0"/"false" は「付けない」の意味なので、有無だけで判定しない。
            // **要素が在ったこと自体も覚えます**(2026-09-01)。
            // 「言わない」と「切ると言った」は別で、前者はスタイルから
            // 受け継ぎ、後者はスタイルを打ち消します
            b"b" if self.in_rpr => { self.fmt.bold = on(&e); self.fmt.itta.bold = true }
            b"i" if self.in_rpr => { self.fmt.italic = on(&e); self.fmt.itta.italic = true }
            b"u" if self.in_rpr => {
                self.fmt.underline = attr(&e, "val").as_deref() != Some("none");
                self.fmt.itta.underline = true;
                // A plain single line is what the model writes by itself
                self.fmt.u_kept = kept_attrs(&e, &["val", "color", "themeColor", "themeTint", "themeShade"], None)
                    .filter(|k| k.attrs.iter().any(|(n, v)| !(n == "w:val" && v == "single")));
            }
            b"strike" if self.in_rpr => { self.fmt.strike = on(&e); self.fmt.itta.strike = true }
            b"caps" if self.in_rpr => self.fmt.caps = on(&e),
            b"snapToGrid" if self.in_rpr && !self.in_ppr => self.fmt.no_snap = !on(&e),
            b"noProof" if self.in_rpr && !self.in_ppr => self.fmt.no_proof = on(&e),
            b"webHidden" if self.in_rpr && !self.in_ppr => self.fmt.web_hidden = on(&e),
            // **字間**(`w:rPr` の `w:spacing`。1/20 pt)。段落の
            // `w:spacing`(行の高さ)とは別物なので、`in_rpr` で分けます
            b"spacing" if self.in_rpr => {
                self.fmt.spacing_pt = attr(&e, "val")
                    .and_then(|v| v.parse::<f32>().ok())
                    .map(|v| v / 20.0)
                    .unwrap_or(0.0);
            }
            // **文字の横倍率**(`w:rPr` の `w:w`。%)
            b"w" if self.in_rpr => {
                self.fmt.w_pct = attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            }
            b"color" if self.in_rpr => {
                self.fmt.color = attr(&e, "val").filter(|v| !v.is_empty() && v != "auto");
                self.fmt.itta.color = true;
                self.fmt.color_kept = kept_attrs(&e, &["themeColor", "themeTint", "themeShade"], self.fmt.color.clone());
            }
            // Font kerning from this size up (half-points, 17.3.2.19)
            b"kern" if self.in_rpr => {
                self.fmt.kern = attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).map(|h| h / 2.0);
            }
            b"vertAlign" if self.in_rpr => {
                match attr(&e, "val").as_deref() {
                    Some("superscript") => self.fmt.superscript = true,
                    Some("subscript") => self.fmt.subscript = true,
                    _ => {}
                }
            }
            b"highlight" if self.in_rpr => {
                self.fmt.highlight = attr(&e, "val").filter(|v| v != "none");
            }

            // 箇条書きは numId で決まる。1 を行頭文字、2 を段落番号として扱う
            // (numbering.xml を持たないので、往復できる最小の約束にしてある)
            b"ilvl" if self.in_ppr => {
                self.ilvl_seen = true;
                self.ilvl = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0).min(8);
            }
            b"numId" if self.in_ppr => self.start_number(g, &e),
            // 段落のスタイル。見出しと目次の行だけを持つ
            b"pStyle" if self.in_ppr => {
                if let Some(v) = attr(&e, "val") {
                    self.pstyle = style_of(&v);
                    // 役割を知らないスタイル名も**捨てない** — 原文のまま運ぶ
                    self.pstyle_id = Some(typeset::canonical_style_name(&v).to_string());
                }
            }
            // 文字スタイル。名前を運んで返すだけ(定義は styles.xml)
            b"rStyle" if self.in_rpr => {
                self.fmt.style_id = attr(&e, "val").filter(|v| !v.is_empty());
            }
            // **`w:outlineLvl` は見出しにしません**(2026-09-09)。前は
            // スタイル名で見出しと分からなくても outlineLvl があれば見出しに
            // していたが、Word では outlineLvl は目次の段階を言うだけで
            // 書式は変えない。見出しにすると見出しの既定の空き(前 9.5pt)と
            // 大きさが付き、法務局の契約書の例は「一 甲は…」の段落が 1 つ
            // ごとに 14pt 開いて 8 頁が 9 頁になっていた。保存でも
            // `w:pStyle` が見出しに書き替わるので、読まない
            b"outlineLvl" if self.in_ppr => {}
            b"framePr" if self.in_ppr => {
                self.dropcap = matches!(attr(&e, "dropCap").as_deref(),
                    Some("drop") | Some("margin"));
                self.frame_pr = (!self.dropcap).then(|| element_as_written(&e));
            }
            // **次の段落と同じ頁に置く**(`w:keepNext`)と
            // **1 行だけを境に残さない**(`w:widowControl`)。
            // どちらも頁の割り方を変えます
            b"keepNext" if self.in_ppr && !self.in_rpr => { self.keep_next = Some(on(&e)); }
            b"keepLines" if self.in_ppr && !self.in_rpr => { self.keep_lines = Some(on(&e)); }
            b"contextualSpacing" if self.in_ppr && !self.in_rpr => { self.contextual = Some(on(&e)); }
            b"widowControl" if self.in_ppr => { self.widow_control = Some(on(&e)); }
            b"pageBreakBefore" if self.in_ppr => {
                self.page_break_before = on(&e);
            }
            b"ind" if self.in_ppr => {
                // The level of the paragraph's own list stands under what the element states
                // (`w:numPr` comes before `w:ind` in `w:pPr`)
                let level = self.list_id.and_then(|n| g.sagari.get(&(n, self.ilvl))).map(|l| (l.0, -l.1));
                let ind = read_ind(&e, level);
                self.ind_itta = ind.stated;
                self.indent = ind.steps;
                [self.left_twips, self.right_twips, self.first_line] = ind.twips;
                self.first_line_chars = ind.first_line_chars;
                self.ind_chars = ind.chars;
            }
            // **行グリッドに合わせない**(`w:pPr` の `w:snapToGrid`。
            // `w:rPr` の中の同名は字の格子の話なので分ける)
            b"snapToGrid" if self.in_ppr && !self.in_rpr => self.no_grid = Some(!on(&e)),
            b"autoSpaceDE" if self.in_ppr && !self.in_rpr => self.auto_space_de = Some(on(&e)),
            b"autoSpaceDN" if self.in_ppr && !self.in_rpr => self.auto_space_dn = Some(on(&e)),
            b"spacing" if self.in_ppr => {
                (self.line_spacing, self.line_pt) = gyou_bairitsu(
                    attr(&e, "line").and_then(|v| v.parse::<f32>().ok()),
                    attr(&e, "lineRule"),
                );
                // A multiple of the line the paragraph states itself,
                // a single line included (17.3.1.33)
                self.line_itta = self.line_spacing > 0.0;
                // **段落の前後の空き**(twips = pt × 20)。
                // 前は読んでいなかったので、開いて保存すると消えていた
                let twips = |n: &str| {
                    attr(&e, n).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 20.0)
                };
                self.space_before_pt = twips("before").unwrap_or(0.0).max(0.0);
                self.space_after_pt = twips("after").unwrap_or(0.0).max(0.0);
                // 「自動」の空き。値は Word が決める(段落の側の `w:before`
                // は使われない)。typeset::Paragraph::auto_before を見てください
                self.auto_before = attr(&e, "beforeAutospacing").map(|v| on_str(&v));
                self.auto_after = attr(&e, "afterAutospacing").map(|v| on_str(&v));
                self.before_itta = attr(&e, "before").is_some();
                self.after_itta = attr(&e, "after").is_some();
                // `w:beforeLines` and `w:afterLines` (17.3.1.33), kept for the save
                self.para_rev.spacing_lines = kept_attrs(&e, &["beforeLines", "afterLines"], Some(spacing_key(self.space_before_pt, self.space_after_pt)));
            }
            b"jc" if self.in_ppr => {
                self.align_itta = true;
                if let Some(v) = attr(&e, "val") { self.align = Align::from_docx(&v); }
            }
            // 表の置き方・スタイル名・列幅の固定(w:tblPr の中)
            b"jc" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.align = attr(&e, "val").map(|v| Align::from_docx(&v));
            },
            b"tblStyle" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.style = attr(&e, "val").filter(|v| !v.is_empty());
            },
            // **表スタイルのどの条件を効かせるか**(`w:tblLook`)。
            // 見出し行や帯を出すかは表ごとに選べます(2026-09-03)
            b"tblLook" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                let on = |k: &str| attr(&e, k).as_deref() == Some("1");
                b.look = typeset::TblLook {
                    first_row: on("firstRow"),
                    last_row: on("lastRow"),
                    first_col: on("firstColumn"),
                    last_col: on("lastColumn"),
                    no_h_band: on("noHBand"),
                    no_v_band: on("noVBand"),
                };
            },
            b"tblLayout" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.fixed_layout = attr(&e, "type").as_deref() == Some("fixed");
            },
            // **浮かぶ表**(`w:tblpPr`)。縦のずれ(`w:tblpY`。twip)を持つ。
            // 用紙や余白に対する位置(`vertAnchor` が page / margin)はまだ
            // 解かないので、ずれ 0 の浮かぶ表として扱う
            b"tblOverlap" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.overlap_never = attr(&e, "val").as_deref() == Some("never");
            },
            b"tblpPr" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.float_pos = Some(float_pos_of(&e));
                let text = !matches!(attr(&e, "vertAnchor").as_deref(), Some("page") | Some("margin"));
                let y = attr(&e, "tblpY").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                b.float_y = Some(if text { twip_mm(y) } else { 0.0 });
                // 横の位置。`tblpXSpec`(左・中央・右)か `tblpX`(twip)
                b.float_x = match attr(&e, "tblpXSpec").as_deref() {
                    Some("center") => Some(typeset::FloatX::Center),
                    Some("right") | Some("outside") => Some(typeset::FloatX::Right),
                    Some("left") | Some("inside") => Some(typeset::FloatX::Left),
                    _ => attr(&e, "tblpX")
                        .and_then(|v| v.parse::<f32>().ok())
                        .map(|x| typeset::FloatX::At(twip_mm(x).max(0.0))),
                };
            },
            // **The table's preferred width** (`w:tblW`, ECMA-376
            // 17.4.63). `pct` is in fiftieths of a percent, so
            // 5000 is 100%. `dxa` is twips, and it is the width
            // the author asked for even when it is wider than the
            // text area: Word's business plan template starts with
            // a 12600 twip table on a 504pt text area and lets it
            // run past both margins (2026-09-21)
            b"tblW" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                match attr(&e, "type").as_deref() {
                    Some("pct") => {
                        b.width_pct = attr(&e, "w")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v / 50.0)
                            .filter(|v| *v > 0.0);
                    }
                    Some("dxa") => {
                        b.width_mm = attr(&e, "w")
                            .and_then(|v| v.parse::<f32>().ok())
                            .filter(|v| *v > 0.0)
                            .map(twip_mm);
                    }
                    _ => {}
                }
            },
            // **表の左のインデント**(`w:tblInd`)。原文のまま持ちます
            b"tblInd" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.ind_twips = attr(&e, "w").and_then(|v| v.parse::<f32>().ok());
            },
            // **見出しの行**(`w:tblHeader`)。この行は紙をまたぐたびに
            // 繰り返します。`w:val="0"` は「繰り返さない」です
            b"tblHeader" => if self.stack.last().is_some() {
                self.row_header = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
            },
            // 行を頁の境で割らない(`w:cantSplit`)
            b"cantSplit" => if self.stack.last().is_some() {
                self.row_keep = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
            },
            // **セルの幅いっぱいに字を配る**(`w:tcFitText`)
            b"tcFitText" if self.in_tcpr => {
                self.cell_fit = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
            }
            // **セルの斜線**(`w:tl2br` は左上から右下、`w:tr2bl` は
            // 左下から右上)。記入しない欄に引きます
            b"tl2br" | b"tr2bl" if self.in_tc_borders => {
                let hiku = !matches!(attr(&e, "val").as_deref(), Some("none") | Some("nil"));
                if n.as_slice() == b"tl2br" {
                    self.cell_borders.diag_down = hiku;
                    self.cell_borders.pens[4] = border_pen(&e);
                } else {
                    self.cell_borders.diag_up = hiku;
                    self.cell_borders.pens[5] = border_pen(&e);
                }
            }
            // 段落の背景色。fill が色(auto 以外)のときだけ
            b"shd" if self.in_ppr && !self.in_rpr => {
                self.shade = attr(&e, "fill")
                    .filter(|v| !v.is_empty() && v != "auto");
                self.para_rev.shd_kept = kept_shd(&e, self.shade.clone());
            }
            // 段落の囲み枠。辺の別は持たない(あれば囲みとみなす)
            // **囲みは辺が1つでも引かれて初めて囲みです。** 空の
            // `<w:pBdr></w:pBdr>` は ONLYOFFICE が全部の段落に書くので、
            // 要素があるだけで囲むと文書中の段落が全部枠に入ります
            // (2026-09-08、発注者の文書で)
            b"pBdr" if self.in_ppr => self.in_pbdr = true,
            // **どの辺を引くか。** `w:tcBorders`(セルの罫線)にも
            // 同じ名前の子が並ぶので、`in_pbdr` で見分けます
            b"top" | b"bottom" | b"left" | b"right" | b"between" if self.in_pbdr => self.start_side(&e, &n),
            b"r" => self.start_run(),
            b"t" => { self.in_text = true; self.cur.clear(); }
            // 脚注・文末脚注の印。空要素で来るのが普通なので実際に効くのは
            // Empty の枝だが、**両方の枝に置く** — 片方の枝でしか見ていない
            // せいで実物を取りこぼした前科がある(xlsx の sheetView)
            b"footnoteReference" | b"endnoteReference" =>
                note_mark(&e, &n, &mut self.para, self.size_pt, &self.font, &self.fmt, &mut self.rep),
            // セル結合。横は列数、縦は restart/continue の区別で持つ
            b"gridSpan" => if self.stack.last().is_some() {
                self.cell_span = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
            },
            // **行の頭(尻)の空の格子**(`w:trPr/w:gridBefore` / `w:gridAfter`)。
            // その数の格子を飛ばして最初のセルを置く。読まないと、セルが
            // 1つ目の格子から詰まって細い列に入り、1字ずつ折れる
            // (岐阜労働局の認定申請書。54 頁になっていた。2026-09-09)
            b"gridBefore" => if self.stack.last().is_some() {
                self.row_grid_before = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
            },
            b"gridAfter" => if self.stack.last().is_some() {
                self.row_grid_after = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
            },
            b"vMerge" => if self.stack.last().is_some() {
                self.cell_vmerge = match attr(&e, "val").as_deref() {
                    Some("restart") => VMerge::Start,
                    // val 無しは「続き」(docx の既定)
                    _ => VMerge::Continue,
                };
            },
            b"vAlign" => if self.stack.last().is_some() {
                self.cell_valign = Some(match attr(&e, "val").as_deref() {
                    Some("center") => book::VAlign::Middle,
                    Some("bottom") => book::VAlign::Bottom,
                    _ => book::VAlign::Top,
                });
            },
            b"trHeight" => if self.stack.last().is_some() {
                self.row_twips = attr(&e, "val").and_then(|v| v.parse().ok());
                // `hRule="exact"` は固定(中身が多くても伸びない)。無しと
                // `atLeast` は下限
                self.row_exact = attr(&e, "hRule").as_deref() == Some("exact");
            },
            // The exceptions of a row to the table's properties (`w:tblPrEx`, 17.4.61), kept
            // as written: where it starts here, and the text taken at its end
            b"tblPrEx" if self.stack.last().is_some_and(|b| b.in_row) => {
                if let Some(b) = self.stack.last_mut() {
                    b.row_x.pr_ex_at = Some(start_pos);
                }
            }
            b"sectPr" => self.start_section(g, r, &e, start_pos),
            // 数式(OMML)。**理解はしないが、捨てない** — sect_raw や
            // 画像と同じ作法で、原文を丸ごと控えて保存で返す。
            //
            // 部分木は読み飛ばす。これが本題でもある: `local()` は接頭辞を
            // 落とすので `<m:t>` は `b"t"` の枝に落ち、**数式の中の字が
            // 本文に混ざっていた**(そして保存すると数式ではなく平文に
            // なっていた)。読み飛ばせば漏れも止まる。
            //
            // `oMathPara`(独立した数式)を先に捕まえるので、その中の
            // `oMath` は read_to_end に呑まれる = 二重に控えない
            b"oMath" | b"oMathPara" => self.start_math(g, r, &e, start_pos),
            // A picture kept in two forms (`mc:AlternateContent`, ECMA-376 Part 3,
            // 10.1): the whole element is one anchor, so a save writes it back as it
            // was read, never the drawing and the VML as two siblings (they were drawn twice)
            b"drawing" | b"pict" | b"object" | b"AlternateContent"
                if n.as_slice() != b"AlternateContent" || picture_alt_parts(&g.xml[start_pos..]).is_some() =>
            self.start_drawing(g, r, &e, &n, start_pos),
            // 記入欄(コンテンツコントロール)。外側の要素を読んで、
            // 中の run に印を付ける(中身は普通の本文として読む)
            b"sdt" => {
                self.sdt_depth += 1;
                self.sdt_frames.push(SdtFrame { start: start_pos, ..Default::default() });
            }
            b"sdtPr" => {
                self.in_sdtpr = true;
                let raw = element_text(g.xml, start_pos, &e).and_then(|x| carry_math(x, &self.ns_decls));
                if let Some(f) = self.sdt_frames.last_mut() {
                    f.pr = raw;
                }
            }
            b"sdtEndPr" => {
                let raw = element_text(g.xml, start_pos, &e).and_then(|x| carry_math(x, &self.ns_decls));
                if let Some(f) = self.sdt_frames.last_mut() {
                    f.end_pr = raw;
                }
            }
            _ if self.in_sdtpr && sdt_pr_elem(&n, &e, &mut self.sdt_now) => {}
            b"sdtContent" => self.start_control_content(g),
            // Tracked changes the file already has. The text inside an
            // insertion (`w:ins`) is read as body text and the text inside
            // a deletion (`w:del`, `w:delText`) is not: the document is
            // shown as if the changes were accepted. The model cannot keep
            // them, so `Document::tracked_changes` is set (from every part,
            // in `read`) and the document is not saved as a docx
            // **Tracked changes** (ECMA-376 17.13.5). Inserted text is
            // read as text and every run in it carries the insertion;
            // deleted text is not part of the text: it becomes a
            // `DelSpan` at the place it stood (the model keeps its XML
            // as it was, and the runs the layout draws)
            b"ins" | b"moveTo" | b"del" | b"moveFrom" => self.start_change(g, r, &e, &n, start_pos),
            // Changes of properties hold the old properties; they are
            // kept as the XML the file had
            b"rPrChange" | b"pPrChange" | b"tblPrChange" | b"tblPrExChange" | b"tblGridChange"
            | b"trPrChange" | b"tcPrChange" | b"cellIns" | b"cellDel" | b"cellMerge"
            | b"numberingChange" => {
                let kind = typeset::RevKind::from_tag(std::str::from_utf8(&n).unwrap_or("")).unwrap();
                let name = e.name().to_owned();
                let (mut inner, mut xmlns) = (String::new(), String::new());
                if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                    let end = r.buffer_position() as usize;
                    inner = super::super::revision::inner_of(&g.xml[start_pos..end]);
                    self.last_pos = end;
                }
                match ns_attrs(&inner, &self.ns_decls, false) {
                    Some(x) => xmlns = x,
                    None => {
                        inner.clear();
                        self.rep.note("変更履歴(元の書式の接頭辞が解決できず、保存で失われる)");
                    }
                }
                let rev = super::super::revision::revision_of(&e, kind, inner, xmlns);
                put_revision(rev, self.in_ppr, self.in_rpr, self.in_numpr, self.in_trpr, &mut self.fmt, &mut self.para_rev, &mut self.stack);
            }
            // The range marks of moves and of custom XML changes
            b"moveFromRangeStart" | b"moveFromRangeEnd" | b"moveToRangeStart" | b"moveToRangeEnd"
            | b"customXmlInsRangeStart" | b"customXmlInsRangeEnd"
            | b"customXmlDelRangeStart" | b"customXmlDelRangeEnd"
            | b"customXmlMoveFromRangeStart" | b"customXmlMoveFromRangeEnd"
            | b"customXmlMoveToRangeStart" | b"customXmlMoveToRangeEnd" => {
                if let Some(m) = range_mark(&e, &n) {
                    place_mark(m, &self.para, &mut self.para_marks, &mut self.pending_marks, &mut self.stack);
                }
            }
            // ページの色(w:background。root 直下)
            b"background" => {
                self.doc.page_color = attr(&e, "color")
                    .filter(|v| !v.is_empty() && v != "auto");
            }
            // A simple field (17.16.19): the runs inside it are its result
            b"fldSimple" => {
                let look = Run { text: String::new(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() };
                self.fr.begin_simple(&self.para, &mut self.para_fields, &look,
                    &attr(&e, "instr").unwrap_or_default(),
                    attr(&e, "dirty"), attr(&e, "fldLock"));
            }
            // ルビ(w:ruby)。読みは w:rt、基底は w:rubyBase から。
            // 基底の中の書式は落ちる(基底はふつう一様なので許す)
            b"ruby" => self.start_ruby(g, r, &e, start_pos),
            b"instrText" => self.in_instr = true,
            // A `w:fldChar` with children (`w:ffData` of a form field):
            // they are kept as written
            b"fldChar" => {
                let name = e.name().to_owned();
                let mut inner = String::new();
                if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                    let end = r.buffer_position() as usize;
                    let raw = &g.xml[start_pos..end];
                    if let (Some(i), Some(j)) = (raw.find('>'), raw.rfind("</")) {
                        if i < j {
                            inner = raw[i + 1..j].to_string();
                        }
                    }
                    self.last_pos = end;
                }
                let look = Run { text: String::new(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() };
                super::super::fieldread::fld_char(&mut self.fr, &e, &mut self.para, &mut self.para_fields, &look, inner);
            }
            other => {
                let _ = other;
            }
        }
    }

    /// An element without content
    pub fn empty(&mut self, g: &Given<'_>, e: BytesStart<'_>, start_pos: usize) {
        let n = local(e.name().as_ref()).to_vec();
        if let Some(b) = self.stack.last_mut() {
            table_extras(&e, &n, b, self.in_tblpr, self.in_tcpr, self.in_trpr);
        }
        para_run_extras(&e, &n, &mut self.pflags, &mut self.fmt, self.in_ppr, self.in_rpr);
        if self.in_ppr && !self.in_rpr && !self.in_mark_chg && n.as_slice() == b"cnfStyle" {
            self.cnf_style = Some(element_as_written(&e));
        }
        if self.in_ppr && self.in_rpr && !self.in_mark_chg && self.w14_open.is_none() {
            keep_mark_rpr(&e, &n, &mut self.para_rev);
        }
        match n.as_slice() {
            // 記入欄の設定は空要素で来る(<w:alias w:val="…"/> 等)
            _ if self.in_sdtpr && sdt_pr_elem(&n, &e, &mut self.sdt_now) => {}
            // **罫線の辺**。`w:val="nil"` と `"none"` は引かない印
            // **セルの余白の辺**(`w:tcMar` と `w:tblCellMar` の子)。
            // 2012 年版の綴りの `w:start` / `w:end` も受けます
            b"top" | b"left" | b"bottom" | b"right" | b"start" | b"end"
                if self.in_tc_mar || self.in_tbl_cell_mar =>
            {
                let mm = attr(&e, "w")
                    .and_then(|v| v.parse::<f32>().ok())
                    .map(twip_mm)
                    .unwrap_or(0.0);
                let at = match n.as_slice() {
                    b"top" => 0,
                    b"right" | b"end" => 1,
                    b"bottom" => 2,
                    _ => 3,
                };
                if self.in_tc_mar {
                    // A side the cell does not name stays NaN and is
                    // taken from the table's tblCellMar in the layout;
                    // it used to become 0 (Word's memo template names
                    // only the bottom, and its row lost 28.8pt)
                    self.cell_mar.get_or_insert([typeset::MARGIN_UNSTATED; 4])[at] = mm;
                } else if let Some(b) = self.stack.last_mut() {
                    b.cell_mar_mm.get_or_insert([0.0; 4])[at] = mm;
                    b.cell_mar_sides |= 1 << at;
                }
            }
            b"top" | b"left" | b"bottom" | b"right" | b"insideH" | b"insideV"
                if self.in_tbl_borders || self.in_tc_borders =>
            self.empty_side(&e, &n),
            // gridCol は空要素で来る
            b"gridCol" => if let Some(b) = self.stack.last_mut() {
                // ECMA-376 Part 1, 17.4.16: an omitted `w` is a width
                // of zero. Skipping it lost the whole grid, and an
                // autofit table spread over the page instead of
                // taking its content's width (the circular's name
                // table, 2026-10-15)
                match attr(&e, "w") {
                    None => b.col_mm.push(0.0),
                    Some(v) => if let Ok(w) = v.parse::<f32>() {
                        b.col_mm.push(twip_mm(w));
                    },
                }
            },
            // **空の段落 `<w:p/>`。** 中身の無い段落を Word はこの形で書く。
            // Start の枝には来ないので、ここで拾わないと**空行がまるごと消える** —
            // 段落の番号がずれ、保存すると行が詰まる。
            // (2026-08-10、他人の docx で本文 76 段落中 28 個がこの形だった。
            //  xlsx の sheetView を Empty の枝でしか読んでいなかったのと**同じ形の穴**)
            b"p" => self.empty_para(),
            // **`w:type="page"` は改ページ**です(2026-09-01 発注者
            // 「告知書がおかしいのは7ページ。重複している」)。
            // 種類を見ずに改行として読んでいたので、内閣府の告知書の
            // 法令の抄が前の頁に重なって出ていました。
            //
            // 段落の途中で割れる形は、次の段落の頭で割ります —
            // この印は段落の最後の run に置かれるのが普通です
            b"br" => self.empty_line_break(&e),
            // **タブの文字は run の中の `w:tab` だけです。**
            // `w:pPr/w:tabs` の中にも同じ名前の要素が並びますが、
            // あちらはタブを打ったとき字が止まる位置の定義です。
            // 見分けていなかったので、内閣府の調査票は開いて保存
            // しただけで行頭にタブが増えていました(2026-09-01)。
            // タブの止まる位置(`w:pPr/w:tabs` の中の `w:tab w:pos`)
            b"tab" if self.in_ppr => {
                let val = attr(&e, "val").unwrap_or_default();
                if val == "clear" {
                    if let Some(v) = attr(&e, "pos").and_then(|v| v.parse::<i32>().ok()) {
                        if !self.tab_clears.contains(&v) {
                            self.tab_clears.push(v);
                        }
                    }
                } else {
                    if let Some(v) = attr(&e, "pos").and_then(|v| v.parse::<i32>().ok()) {
                        if v > 0 && !self.tab_stops.iter().any(|t| t.twips == v) {
                            self.tab_stops.push(typeset::TabStop {
                                twips: v,
                                kind: typeset::TabStop::kind_of(&val),
                                leader: typeset::TabStop::leader_of(
                                    &attr(&e, "leader").unwrap_or_default(),
                                ),
                            });
                        }
                    }
                }
            }
            // A symbol of a font (`w:sym`, 17.3.3.30): the character `w:char` in the font `w:font`
            b"sym" if !self.in_ppr && !self.in_rpr => if let Some(p) = self.para.as_mut() {
                let ch = attr(&e, "char").and_then(|h| u32::from_str_radix(h.trim(), 16).ok()).and_then(char::from_u32);
                if let (Some(ch), Some(face)) = (ch, attr(&e, "font").filter(|f| !f.is_empty())) {
                    let mut f = self.fmt.clone();
                    f.sym_font = Some(face.clone());
                    p.push(Run { text: ch.to_string(), size_pt: self.size_pt, font: Some(face), fmt: f });
                }
            },
            b"noBreakHyphen" if !self.in_ppr && !self.in_rpr => if let Some(p) = self.para.as_mut() {
                p.push(Run { text: "\u{2011}".into(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() }) },
            b"tab" if !self.in_ppr => if let Some(p) = self.para.as_mut() {
                p.push(Run { text: "\t".into(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() }) },
            b"sz" if self.in_rpr => {
                if let Some(v) = attr(&e, "val") {
                    if let Ok(h) = v.parse::<f32>() {
                        self.size_pt = Some(h / 2.0);
                        // the paragraph mark's own size (`w:pPr/w:rPr`)
                        if self.in_ppr { self.mark_pt = self.size_pt; }
                    }
                }
            }
            b"rFonts" if self.in_rpr => {
                // **和文の書体と欧文の書体は別です**(2026-09-09)。前は
                // eastAsia → ascii → hAnsi の順に1つ取っていたので、
                // `w:hAnsi="Times New Roman"` だけの run の和文を Times で
                // 測り、全角空白が半分の幅になっていた(岐阜労働局の様式)。
                // `w:hint="eastAsia"` は「半角も和文の書体で」の印
                self.font_ea = attr(&e, "eastAsia").filter(|s| !s.is_empty());
                self.font_latin = attr(&e, "ascii")
                    .or_else(|| attr(&e, "hAnsi"))
                    .filter(|s| !s.is_empty());
                self.hint_ea = attr(&e, "hint").as_deref() == Some("eastAsia");
                // ASCII text takes `w:ascii` only (17.3.2.26); a run with the hint and with
                // `w:hAnsi` alone has no face of its own for it
                if self.hint_ea && self.font_ea.is_none() && attr(&e, "ascii").filter(|s| !s.is_empty()).is_none() {
                    self.font_latin = None;
                }
                self.fmt.hint_ea = self.hint_ea;
                self.fmt.fonts_kept = kept_attrs(&e, RFONTS_ATTRS, None);
                if let Some(c) = attr(&e, "cs").filter(|s| !s.is_empty()) {
                    self.fmt.cs.get_or_insert_with(Default::default).font = Some(c);
                }
                self.font = erabu_font("", &self.font_ea, &self.font_latin, self.hint_ea);
                if self.in_ppr { self.mark_font = self.font.clone(); }
            }
            // w:val="0"/"false" は「付けない」の意味なので、有無だけで判定しない。
            // **要素が在ったこと自体も覚えます**(2026-09-01)。
            // 「言わない」と「切ると言った」は別で、前者はスタイルから
            // 受け継ぎ、後者はスタイルを打ち消します
            _ if self.in_rpr && !self.in_ppr && rpr_raw_wanted(&e) => keep_rpr_raw(&mut self.fmt, &e),
            b"b" if self.in_rpr => { self.fmt.bold = on(&e); self.fmt.itta.bold = true }
            b"i" if self.in_rpr => { self.fmt.italic = on(&e); self.fmt.itta.italic = true }
            b"u" if self.in_rpr => {
                self.fmt.underline = attr(&e, "val").as_deref() != Some("none");
                self.fmt.itta.underline = true;
                // A plain single line is what the model writes by itself
                self.fmt.u_kept = kept_attrs(&e, &["val", "color", "themeColor", "themeTint", "themeShade"], None)
                    .filter(|k| k.attrs.iter().any(|(n, v)| !(n == "w:val" && v == "single")));
            }
            b"strike" if self.in_rpr => { self.fmt.strike = on(&e); self.fmt.itta.strike = true }
            b"caps" if self.in_rpr => self.fmt.caps = on(&e),
            b"snapToGrid" if self.in_rpr && !self.in_ppr => self.fmt.no_snap = !on(&e),
            b"noProof" if self.in_rpr && !self.in_ppr => self.fmt.no_proof = on(&e),
            b"webHidden" if self.in_rpr && !self.in_ppr => self.fmt.web_hidden = on(&e),
            // **字間**(`w:rPr` の `w:spacing`。1/20 pt)。段落の
            // `w:spacing`(行の高さ)とは別物なので、`in_rpr` で分けます
            b"spacing" if self.in_rpr => {
                self.fmt.spacing_pt = attr(&e, "val")
                    .and_then(|v| v.parse::<f32>().ok())
                    .map(|v| v / 20.0)
                    .unwrap_or(0.0);
            }
            // **文字の横倍率**(`w:rPr` の `w:w`。%)
            b"w" if self.in_rpr => {
                self.fmt.w_pct = attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            }
            b"color" if self.in_rpr => {
                self.fmt.color = attr(&e, "val").filter(|v| !v.is_empty() && v != "auto");
                self.fmt.itta.color = true;
                self.fmt.color_kept = kept_attrs(&e, &["themeColor", "themeTint", "themeShade"], self.fmt.color.clone());
            }
            // Font kerning from this size up (half-points, 17.3.2.19)
            b"kern" if self.in_rpr => {
                self.fmt.kern = attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).map(|h| h / 2.0);
            }
            b"vertAlign" if self.in_rpr => {
                match attr(&e, "val").as_deref() {
                    Some("superscript") => self.fmt.superscript = true,
                    Some("subscript") => self.fmt.subscript = true,
                    _ => {}
                }
            }
            b"highlight" if self.in_rpr => {
                self.fmt.highlight = attr(&e, "val").filter(|v| v != "none");
            }

            // 箇条書きは numId で決まる。1 を行頭文字、2 を段落番号として扱う
            // (numbering.xml を持たないので、往復できる最小の約束にしてある)
            b"ilvl" if self.in_ppr => {
                self.ilvl_seen = true;
                self.ilvl = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0).min(8);
            }
            b"numId" if self.in_ppr => self.empty_number(g, &e),
            // 段落のスタイル。見出しと目次の行だけを持つ
            b"pStyle" if self.in_ppr => {
                if let Some(v) = attr(&e, "val") {
                    self.pstyle = style_of(&v);
                    // 役割を知らないスタイル名も**捨てない** — 原文のまま運ぶ
                    self.pstyle_id = Some(typeset::canonical_style_name(&v).to_string());
                }
            }
            // 文字スタイル。名前を運んで返すだけ(定義は styles.xml)
            b"rStyle" if self.in_rpr => {
                self.fmt.style_id = attr(&e, "val").filter(|v| !v.is_empty());
            }
            // **`w:outlineLvl` は見出しにしません**(2026-09-09)。前は
            // スタイル名で見出しと分からなくても outlineLvl があれば見出しに
            // していたが、Word では outlineLvl は目次の段階を言うだけで
            // 書式は変えない。見出しにすると見出しの既定の空き(前 9.5pt)と
            // 大きさが付き、法務局の契約書の例は「一 甲は…」の段落が 1 つ
            // ごとに 14pt 開いて 8 頁が 9 頁になっていた。保存でも
            // `w:pStyle` が見出しに書き替わるので、読まない
            b"outlineLvl" if self.in_ppr => {}
            b"framePr" if self.in_ppr => {
                self.dropcap = matches!(attr(&e, "dropCap").as_deref(),
                    Some("drop") | Some("margin"));
                self.frame_pr = (!self.dropcap).then(|| element_as_written(&e));
            }
            // **次の段落と同じ頁に置く**(`w:keepNext`)と
            // **1 行だけを境に残さない**(`w:widowControl`)。
            // どちらも頁の割り方を変えます
            b"keepNext" if self.in_ppr && !self.in_rpr => { self.keep_next = Some(on(&e)); }
            b"keepLines" if self.in_ppr && !self.in_rpr => { self.keep_lines = Some(on(&e)); }
            b"contextualSpacing" if self.in_ppr && !self.in_rpr => { self.contextual = Some(on(&e)); }
            b"widowControl" if self.in_ppr => { self.widow_control = Some(on(&e)); }
            b"pageBreakBefore" if self.in_ppr => {
                self.page_break_before = on(&e);
            }
            b"ind" if self.in_ppr => {
                // The level of the paragraph's own list stands under what the element states
                // (`w:numPr` comes before `w:ind` in `w:pPr`)
                let level = self.list_id.and_then(|n| g.sagari.get(&(n, self.ilvl))).map(|l| (l.0, -l.1));
                let ind = read_ind(&e, level);
                self.ind_itta = ind.stated;
                self.indent = ind.steps;
                [self.left_twips, self.right_twips, self.first_line] = ind.twips;
                self.first_line_chars = ind.first_line_chars;
                self.ind_chars = ind.chars;
            }
            b"snapToGrid" if self.in_ppr && !self.in_rpr => self.no_grid = Some(!on(&e)),
            b"autoSpaceDE" if self.in_ppr && !self.in_rpr => self.auto_space_de = Some(on(&e)),
            b"autoSpaceDN" if self.in_ppr && !self.in_rpr => self.auto_space_dn = Some(on(&e)),
            b"spacing" if self.in_ppr => {
                (self.line_spacing, self.line_pt) = gyou_bairitsu(
                    attr(&e, "line").and_then(|v| v.parse::<f32>().ok()),
                    attr(&e, "lineRule"),
                );
                self.line_itta = self.line_spacing > 0.0;
                // **こちらは空要素(`<w:spacing …/>`)の腕。**
                // 実際に書かれるのはほぼこちらなので、上の Start の腕
                // だけ直しても効かない(2026-08-15 に踏んだ)
                let twips = |n: &str| {
                    attr(&e, n).and_then(|v| v.parse::<f32>().ok()).map(|v| v / 20.0)
                };
                self.space_before_pt = twips("before").unwrap_or(0.0).max(0.0);
                self.space_after_pt = twips("after").unwrap_or(0.0).max(0.0);
                // 「自動」の空き。値は Word が決める(段落の側の `w:before`
                // は使われない)。typeset::Paragraph::auto_before を見てください
                self.auto_before = attr(&e, "beforeAutospacing").map(|v| on_str(&v));
                self.auto_after = attr(&e, "afterAutospacing").map(|v| on_str(&v));
                self.before_itta = attr(&e, "before").is_some();
                self.after_itta = attr(&e, "after").is_some();
                // `w:beforeLines` and `w:afterLines` (17.3.1.33), kept for the save
                self.para_rev.spacing_lines = kept_attrs(&e, &["beforeLines", "afterLines"], Some(spacing_key(self.space_before_pt, self.space_after_pt)));
            }
            b"jc" if self.in_ppr => {
                self.align_itta = true;
                if let Some(v) = attr(&e, "val") { self.align = Align::from_docx(&v); }
            }
            // 表の置き方・スタイル名・列幅の固定(w:tblPr の中)
            b"jc" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.align = attr(&e, "val").map(|v| Align::from_docx(&v));
            },
            b"tblStyle" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.style = attr(&e, "val").filter(|v| !v.is_empty());
            },
            // **表スタイルのどの条件を効かせるか**(`w:tblLook`)。
            // 見出し行や帯を出すかは表ごとに選べます(2026-09-03)
            b"tblLook" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                let on = |k: &str| attr(&e, k).as_deref() == Some("1");
                b.look = typeset::TblLook {
                    first_row: on("firstRow"),
                    last_row: on("lastRow"),
                    first_col: on("firstColumn"),
                    last_col: on("lastColumn"),
                    no_h_band: on("noHBand"),
                    no_v_band: on("noVBand"),
                };
            },
            b"tblLayout" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.fixed_layout = attr(&e, "type").as_deref() == Some("fixed");
            },
            // **浮かぶ表**(`w:tblpPr`)。縦のずれ(`w:tblpY`。twip)を持つ。
            // 用紙や余白に対する位置(`vertAnchor` が page / margin)はまだ
            // 解かないので、ずれ 0 の浮かぶ表として扱う
            b"tblOverlap" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.overlap_never = attr(&e, "val").as_deref() == Some("never");
            },
            b"tblpPr" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.float_pos = Some(float_pos_of(&e));
                let text = !matches!(attr(&e, "vertAnchor").as_deref(), Some("page") | Some("margin"));
                let y = attr(&e, "tblpY").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                b.float_y = Some(if text { twip_mm(y) } else { 0.0 });
                // 横の位置。`tblpXSpec`(左・中央・右)か `tblpX`(twip)
                b.float_x = match attr(&e, "tblpXSpec").as_deref() {
                    Some("center") => Some(typeset::FloatX::Center),
                    Some("right") | Some("outside") => Some(typeset::FloatX::Right),
                    Some("left") | Some("inside") => Some(typeset::FloatX::Left),
                    _ => attr(&e, "tblpX")
                        .and_then(|v| v.parse::<f32>().ok())
                        .map(|x| typeset::FloatX::At(twip_mm(x).max(0.0))),
                };
            },
            // **The table's preferred width** (`w:tblW`, ECMA-376
            // 17.4.63). `pct` is in fiftieths of a percent, so
            // 5000 is 100%. `dxa` is twips, and it is the width
            // the author asked for even when it is wider than the
            // text area: Word's business plan template starts with
            // a 12600 twip table on a 504pt text area and lets it
            // run past both margins (2026-09-21)
            b"tblW" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                match attr(&e, "type").as_deref() {
                    Some("pct") => {
                        b.width_pct = attr(&e, "w")
                            .and_then(|v| v.parse::<f32>().ok())
                            .map(|v| v / 50.0)
                            .filter(|v| *v > 0.0);
                    }
                    Some("dxa") => {
                        b.width_mm = attr(&e, "w")
                            .and_then(|v| v.parse::<f32>().ok())
                            .filter(|v| *v > 0.0)
                            .map(twip_mm);
                    }
                    _ => {}
                }
            },
            // **表の左のインデント**(`w:tblInd`)。原文のまま持ちます
            b"tblInd" if self.in_tblpr => if let Some(b) = self.stack.last_mut() {
                b.ind_twips = attr(&e, "w").and_then(|v| v.parse::<f32>().ok());
            },
            // **見出しの行**(`w:tblHeader`)。この行は紙をまたぐたびに
            // 繰り返します。`w:val="0"` は「繰り返さない」です
            b"tblHeader" => if self.stack.last().is_some() {
                self.row_header = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
            },
            // 行を頁の境で割らない(`w:cantSplit`)
            b"cantSplit" => if self.stack.last().is_some() {
                self.row_keep = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
            },
            // **セルの幅いっぱいに字を配る**(`w:tcFitText`)
            b"tcFitText" if self.in_tcpr => {
                self.cell_fit = !matches!(attr(&e, "val").as_deref(), Some("0") | Some("false"));
            }
            // **セルの斜線**(`w:tl2br` は左上から右下、`w:tr2bl` は
            // 左下から右上)。記入しない欄に引きます
            b"tl2br" | b"tr2bl" if self.in_tc_borders => {
                let hiku = !matches!(attr(&e, "val").as_deref(), Some("none") | Some("nil"));
                if n.as_slice() == b"tl2br" {
                    self.cell_borders.diag_down = hiku;
                    self.cell_borders.pens[4] = border_pen(&e);
                } else {
                    self.cell_borders.diag_up = hiku;
                    self.cell_borders.pens[5] = border_pen(&e);
                }
            }
            // **The cell's fill** (`w:tcPr/w:shd`, ECMA-376 17.4.32).
            // Word writes it as an empty element, and only the branch
            // for a start element read it, so no cell of a Word file
            // was ever filled. The title of Word's executive summary
            // template is white on a 595959 cell, and it came out
            // white on white paper (2026-09-21)
            b"shd" if self.in_tcpr => {
                self.cell_shade = Some(attr(&e, "fill")
                    .filter(|v| !v.is_empty() && v != "auto"));
                self.cell_shade_kept = kept_shd(&e, self.cell_shade.clone().flatten());
            }
            // 段落の背景色。fill が色(auto 以外)のときだけ
            b"shd" if self.in_ppr && !self.in_rpr => {
                self.shade = attr(&e, "fill")
                    .filter(|v| !v.is_empty() && v != "auto");
                self.para_rev.shd_kept = kept_shd(&e, self.shade.clone());
            }
            // 段落の囲み枠。辺の別は持たない(あれば囲みとみなす)
            // **囲みは辺が1つでも引かれて初めて囲みです。** 空の
            // `<w:pBdr></w:pBdr>` は ONLYOFFICE が全部の段落に書くので、
            // 要素があるだけで囲むと文書中の段落が全部枠に入ります
            // (2026-09-08、発注者の文書で)
            b"pBdr" if self.in_ppr => self.in_pbdr = true,
            // **どの辺を引くか。** `w:tcBorders`(セルの罫線)にも
            // 同じ名前の子が並ぶので、`in_pbdr` で見分けます
            b"top" | b"bottom" | b"left" | b"right" | b"between" if self.in_pbdr => self.empty_side_2(&e, &n),
            // セル結合(空要素で来るのが普通の形)
            b"gridSpan" => if self.stack.last().is_some() {
                self.cell_span = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
            },
            // **行の頭(尻)の空の格子**(`w:trPr/w:gridBefore` / `w:gridAfter`)。
            // その数の格子を飛ばして最初のセルを置く。読まないと、セルが
            // 1つ目の格子から詰まって細い列に入り、1字ずつ折れる
            // (岐阜労働局の認定申請書。54 頁になっていた。2026-09-09)
            b"gridBefore" => if self.stack.last().is_some() {
                self.row_grid_before = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
            },
            b"gridAfter" => if self.stack.last().is_some() {
                self.row_grid_after = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
            },
            b"vMerge" => if self.stack.last().is_some() {
                self.cell_vmerge = match attr(&e, "val").as_deref() {
                    Some("restart") => VMerge::Start,
                    _ => VMerge::Continue,
                };
            },
            b"vAlign" => if self.stack.last().is_some() {
                self.cell_valign = Some(match attr(&e, "val").as_deref() {
                    Some("center") => book::VAlign::Middle,
                    Some("bottom") => book::VAlign::Bottom,
                    _ => book::VAlign::Top,
                });
            },
            b"trHeight" => if self.stack.last().is_some() {
                self.row_twips = attr(&e, "val").and_then(|v| v.parse().ok());
                // `hRule="exact"` は固定(中身が多くても伸びない)。無しと
                // `atLeast` は下限
                self.row_exact = attr(&e, "hRule").as_deref() == Some("exact");
            },
            b"drawing" | b"pict" | b"object" =>
                self.rep.note(&format!("w:{}", String::from_utf8_lossy(&n))),
            // 脚注・文末脚注の印。**模型に持てない** — 本文を作り直すときに
            // 落ちるので、footnotes.xml だけが行き場を失って残る。
            // 直せていない物を黙って落とさないために、帳簿には必ず出す
            // (2026-08-10、genoffice の読み手と突き合わせて分かった。
            //  空要素で来るのが普通だが、念のため Start の枝にも置いてある —
            //  xlsx の sheetView を Empty の枝でしか読んでいなかった轍を踏まない)
            b"footnoteReference" | b"endnoteReference" =>
                note_mark(&e, &n, &mut self.para, self.size_pt, &self.font, &self.fmt, &mut self.rep),
            // ページの色(空要素で来るのが普通の形)
            b"background" => {
                self.doc.page_color = attr(&e, "color")
                    .filter(|v| !v.is_empty() && v != "auto");
            }
            // Tracked changes as empty elements: the mark of a paragraph, of a
            // row, of numbering; a cell's; the range marks
            b"ins" | b"moveTo" | b"del" | b"moveFrom" if (self.in_ppr && self.in_rpr) || self.in_numpr || self.in_trpr => {
                let kind = typeset::RevKind::from_tag(std::str::from_utf8(&n).unwrap_or("")).unwrap();
                let rev = super::super::revision::revision_of(&e, kind, String::new(), String::new());
                put_revision(rev, self.in_ppr, self.in_rpr, self.in_numpr, self.in_trpr, &mut self.fmt, &mut self.para_rev, &mut self.stack);
            }
            b"cellIns" | b"cellDel" | b"cellMerge" | b"numberingChange" => {
                let kind = typeset::RevKind::from_tag(std::str::from_utf8(&n).unwrap_or("")).unwrap();
                let rev = super::super::revision::revision_of(&e, kind, String::new(), String::new());
                put_revision(rev, self.in_ppr, self.in_rpr, self.in_numpr, self.in_trpr, &mut self.fmt, &mut self.para_rev, &mut self.stack);
            }
            b"moveFromRangeStart" | b"moveFromRangeEnd" | b"moveToRangeStart" | b"moveToRangeEnd"
            | b"customXmlInsRangeStart" | b"customXmlInsRangeEnd"
            | b"customXmlDelRangeStart" | b"customXmlDelRangeEnd"
            | b"customXmlMoveFromRangeStart" | b"customXmlMoveFromRangeEnd"
            | b"customXmlMoveToRangeStart" | b"customXmlMoveToRangeEnd" => {
                if let Some(m) = range_mark(&e, &n) {
                    place_mark(m, &self.para, &mut self.para_marks, &mut self.pending_marks, &mut self.stack);
                }
            }
            // Bookmarks (ECMA-376 17.13.6): both marks are kept at the place
            // they have in the file ([`place_mark`])
            b"bookmarkStart" | b"bookmarkEnd" => {
                if let Some(m) = bookmark_mark(&e, n.as_slice() == b"bookmarkStart") {
                    place_mark(m, &self.para, &mut self.para_marks, &mut self.pending_marks, &mut self.stack);
                }
            }
            // コメント。id が comments.xml で引けたら**段落のコメント**として
            // 持つ(保存で作り直す)。引けなければ原文を控えて生かす
            b"commentRangeStart" | b"commentRangeEnd" => {
                let known = attr(&e, "id").is_some_and(|i| g.cmts.contains_key(&i));
                if known {
                    if let (Some(id), Some(runs)) = (attr(&e, "id"), self.para.as_ref()) {
                        let at = runs.iter().map(|r| r.text.len()).sum::<usize>();
                        if n.as_slice() == b"commentRangeStart" {
                            self.cmt_starts.insert(id, at);
                        } else {
                            self.cmt_ends.insert(id, at);
                        }
                    }
                }
                if !known
                    && self.para.is_some() {
                        let raw = &g.xml[start_pos..self.last_pos];
                        self.anchors.push(raw.trim().to_string());
                        self.rep.note("しおり・コメントの印(段落の頭に寄るが、保存で残る)");
                    }
            }
            b"commentReference" => self.empty_comment(g, &e, start_pos),
            // `w:fldChar` is an empty element in the usual form
            b"fldChar" => {
                let look = Run { text: String::new(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() };
                super::super::fieldread::fld_char(&mut self.fr, &e, &mut self.para, &mut self.para_fields, &look, String::new());
            }
            b"fldSimple" => {
                // A simple field with no content
                let look = Run { text: String::new(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() };
                self.fr.begin_simple(&self.para, &mut self.para_fields, &look,
                    &attr(&e, "instr").unwrap_or_default(),
                    attr(&e, "dirty"), attr(&e, "fldLock"));
                self.fr.end(&mut self.para, &mut self.para_fields, &look);
            }
            _ => {}
        }
    }

    /// An element ends
    pub fn end(&mut self, g: &Given<'_>, r: &mut Reader<&[u8]>, e: BytesEnd<'_>) {
        let n = local(e.name().as_ref()).to_vec();
        if self.w14_open.as_ref().is_some_and(|(_, q)| q.as_bytes() == e.name().as_ref()) {
            if let Some((from, q)) = self.w14_open.take() {
                if self.in_ppr {
                    // The paragraph mark's own run properties, written as read
                    self.para_rev.mark_rpr.get_or_insert_with(Default::default).xml.push_str(&g.xml[from..self.last_pos]);
                } else {
                    keep_rpr_raw_text(&mut self.fmt, q, g.xml[from..self.last_pos].to_string());
                }
            }
        }
        if matches!(n.as_slice(), b"rPrChange" | b"pPrChange") {
            self.in_mark_chg = false;
        }
        match n.as_slice() {
            b"sdtPr" => self.in_sdtpr = false,
            b"sdt" => self.end_control(),
            b"t" => {
                self.in_text = false;
                if self.fr.hiding() {
                    // The result of a field the model replaces (a page number,
                    // a cross reference, a mail merge field). A cross reference
                    // shows it, so it is held; a page number drops it
                    let look = Run { text: String::new(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() };
                    self.fr.hide_text(&std::mem::take(&mut self.cur), &look);
                } else if !self.cur.is_empty() {
                    if let Some(p) = self.para.as_mut() {
                        {
                            // **和文と欧文が混ざる run は、字の種類で切って別の run にする**
                            // (2026-09-09)。Word は「平成28年度」の 28 を欧文の書体
                            // (Century)で組む。1 つの書体で測ると幅がずれ、折れる所が
                            // 変わる(288 枚の違いの大半が折り返しの違いだった)
                            let text = std::mem::take(&mut self.cur);
                            for (kire, ea) in kiru_moji(&text, &self.font_ea, &self.font_latin, self.hint_ea) {
                                let face = if ea { self.font_ea.clone() } else { self.font_latin.clone().or_else(|| self.font_ea.clone()) };
                                p.push(Run { text: kire, size_pt: self.size_pt, font: face, fmt: self.fmt.clone() });
                            }
                        }
                    }
                }
            }
            b"instrText" => {
                self.in_instr = false;
                // The runs the instruction text makes, cut by script as the
                // text of a run is, for `EQ` whose text is in the instruction
                let text = self.fr.piece_text().to_string();
                let runs: Vec<Run> = kiru_moji(&text, &self.font_ea, &self.font_latin, self.hint_ea)
                    .into_iter()
                    .map(|(kire, ea)| Run {
                        text: kire,
                        size_pt: self.size_pt,
                        font: if ea { self.font_ea.clone() } else { self.font_latin.clone().or_else(|| self.font_ea.clone()) },
                        fmt: self.fmt.clone(),
                    })
                    .collect();
                self.fr.instr_end(&mut self.para_fields, runs);
            }
            // The end of a simple field: its runs have come
            b"fldSimple" => {
                let look = Run { text: String::new(), size_pt: self.size_pt, font: self.font.clone(), fmt: self.fmt.clone() };
                self.fr.end(&mut self.para, &mut self.para_fields, &look);
            }
            b"rPr" => {
                if self.in_ppr && self.in_rpr {
                    self.mark_fmt = CharFormat { sdt: None, sdt_raw: None, rev: None, rpr_change: None, field: None, link: None, link_attrs: None, ..self.fmt.clone() };
                }
                if !self.in_ppr && self.rpr_depth > 0 {
                    self.rpr_depth -= 1;
                    if self.rpr_depth == 0 {
                        self.run_rpr_xml = g.xml[self.rpr_from..self.last_pos].to_string();
                    }
                }
                self.in_rpr = false;
                // What the run's own size and weight were next to its complex script ones
                if let Some(c) = self.fmt.cs.as_mut() {
                    c.size_at = self.size_pt;
                    c.bold_at = self.fmt.bold;
                    c.italic_at = self.fmt.italic;
                }
            }
            b"hyperlink" => {
                self.cur_link = None;
                self.cur_link_attrs = None;
            }
            b"pPr" => {
                self.in_ppr = false;
                // The mark's size and font (`w:pPr/w:rPr`) must not leak
                // into the runs that follow: a run without `w:sz` has the
                // style's size, not the mark's (2026-09-19, Word's resume:
                // the run holding a rule under the subtitle came out 14pt)
                self.size_pt = None;
                self.font = None;
                // The faces of the mark go the same way. A run's text is
                // split and measured with `font_ea` / `font_latin`, so
                // leaving them set let `w:pPr/w:rPr/w:rFonts` pick the
                // face of every run in the paragraph (ECMA-376 17.3.1.29
                // says those run properties belong to the paragraph mark).
                // Word's "Creative teaching resume" names
                // `w:ascii="Times"` on the mark of its OBJECTIVE heading
                // and `w:eastAsia="MS Mincho"` on the mark of its first
                // date line, and Word draws both in the style's Posterama
                self.font_ea = None;
                self.font_latin = None;
                self.hint_ea = false;
            }
            b"pBdr" => self.in_pbdr = false,
            b"numPr" => self.in_numpr = false,
            b"trPr" => self.in_trpr = false,
            b"tblPrEx" => if let Some(b) = self.stack.last_mut() {
                if let Some(at) = b.row_x.pr_ex_at.take() {
                    b.row_x.pr_ex = g.xml[at..r.buffer_position() as usize].to_string();
                }
            },
            // The end of an element that held runs of an insertion, or none
            b"ins" | b"del" | b"moveFrom" | b"moveTo" => {
                if let Some(Some(prev)) = self.ins_stack.pop() {
                    self.cur_ins = prev;
                }
            }
            b"tblPr" => self.in_tblpr = false,
            b"p" => self.end_para(g),
            b"tc" => if let Some(b) = self.stack.last_mut() {
                // 枠の段落だけで終わったセルは、そのまま段落として置く
                if let Some(cap) = self.pending_cap.take() {
                    b.cell.push(Paragraph {
                        dropcap: true,
                        line_spacing: 1.0,
                        runs: cap,
                        bookmarks: std::mem::take(&mut self.pending_cap_marks),
                        ..Default::default()
                    });
                }
                // Marks left at the end of the cell go after its last paragraph
                pending_to_last(&mut b.cell, &mut self.pending_marks);
                b.in_cell = false;
                let paras = std::mem::take(&mut b.cell);
                b.row.push(Cellbox {
                    paragraphs: paras,
                    borders: self.cell_borders,
                    col_span: self.cell_span,
                    v_merge: self.cell_vmerge,
                    valign: self.cell_valign.unwrap_or(book::VAlign::Top),
                    valign_itta: self.cell_valign.is_some(),
                    shade_itta: self.cell_shade.is_some(),
                    shade: self.cell_shade.take().flatten(),
                    shade_kept: self.cell_shade_kept.take(),
                    mar_mm: self.cell_mar.take(),
                    fit_text: self.cell_fit,
                    text_dir: std::mem::take(&mut b.cell_x.text_dir),
                    hide_mark: std::mem::take(&mut b.cell_x.hide_mark),
                    cnf_style: std::mem::take(&mut b.cell_x.cnf_style),
                    no_wrap: std::mem::take(&mut b.cell_x.no_wrap),
                    tcw: std::mem::take(&mut b.cell_x.w).map(|w| (w, 0)),
                    row_pad: None,
                    odf_formula: None,
                    odf_valued: false,
                    covered_rules_pt: None,
                    sdt: typeset::CellSdt { open: std::mem::take(&mut self.pending_cell_sdt), ..Default::default() },
                });
                // The controls of cells and rows that start at this cell have a cell now
                if let Some(c) = b.row.last() {
                    for o in &c.sdt.open {
                        for f in self.sdt_frames.iter_mut() {
                            if f.block.as_ref().is_some_and(|r| r.uid == o.uid) {
                                f.taken = true;
                            }
                        }
                    }
                }
                self.cell_span = 0;
                self.cell_vmerge = VMerge::None;
                self.cell_valign = None;
                self.cell_borders = typeset::CellBorders::default();
                self.cell_fit = false;
            },
            b"tblBorders" => self.in_tbl_borders = false,
            b"tcPr" => self.in_tcpr = false,
            b"tcBorders" => self.in_tc_borders = false,
            b"tcMar" => self.in_tc_mar = false,
            b"tblCellMar" => self.in_tbl_cell_mar = false,
            b"tr" => if let Some(b) = self.stack.last_mut() {
                b.in_row = false;
                // **見出しの行は最初の行だけ持ちます**(2026-09-03)。
                // 模型は「見出しの行があるか」の1つしか持たないので、
                // 2行目以降に付いた `w:tblHeader` は落とします
                if self.row_header && b.rows.is_empty() {
                    b.header_row = true;
                }
                self.row_header = false;
                let mut row = std::mem::take(&mut b.row);
                // 頭と尻の空の格子は、罫線の無い空のセルで埋める
                // The cell is marked ([`typeset::RowPad`]) so that saving
                // writes `w:gridBefore` / `w:gridAfter` and the preferred
                // widths `w:wBefore` / `w:wAfter` (17.4.15, 17.4.14, 17.4.86,
                // 17.4.85) instead of a cell
                let row_x = std::mem::take(&mut b.row_x);
                b.row_jc.push(row_x.jc);
                b.row_hrule.push(row_x.hrule);
                b.row_pr_ex.push(row_x.pr_ex.clone());
                b.row_pr_raw.push(row_x.raw.clone());
                let kara = |n: u8, after: bool, w: Option<typeset::StatedWidth>| Cellbox {
                    col_span: n,
                    borders: typeset::CellBorders {
                        top: Some(false), left: Some(false), bottom: Some(false), right: Some(false),
                        ..Default::default()
                    },
                    row_pad: Some(typeset::RowPad { after, w }),
                    odf_formula: None,
                    odf_valued: false,
                    covered_rules_pt: None,
                    ..Default::default()
                };
                if self.row_grid_before > 0 {
                    row.insert(0, kara(self.row_grid_before, false, row_x.w_before));
                }
                if self.row_grid_after > 0 {
                    row.push(kara(self.row_grid_after, true, row_x.w_after));
                }
                self.row_grid_before = 0;
                self.row_grid_after = 0;
                b.rows.push(row);
                // 指定の無い行は 0(= 中身なり)。**行と同じ長さで
                // 持つ**ので、後ろの行だけ高さが付いていても
                // 添字がずれません
                b.row_mm.push(self.row_twips.take().map_or(0.0, |t| twip_mm(t as f32)));
                b.row_exact.push(self.row_exact);
                b.row_keep.push(self.row_keep);
                self.row_exact = false;
                self.row_keep = false;
            },
            b"tbl" => self.end_table(g),
            _ => {}
        }
    }

    /// `w:tbl`
    fn start_table(&mut self, start_pos: usize) {
        // 入れ子なら、外側のセルと行の読みかけを外側の表に預ける
        if let Some(outer) = self.stack.last_mut() {
            outer.saved = Some(SavedCell {
                span: self.cell_span,
                vmerge: self.cell_vmerge,
                valign: self.cell_valign,
                shade: self.cell_shade.clone(),
                shade_kept: self.cell_shade_kept.clone(),
                borders: self.cell_borders,
                mar: self.cell_mar,
                fit: self.cell_fit,
                grid_before: self.row_grid_before,
                grid_after: self.row_grid_after,
                row_twips: self.row_twips,
                row_exact: self.row_exact,
                row_keep: self.row_keep,
                row_header: self.row_header,
            });
            // **中の表は白紙の状態から読む**(2026-09-09)。外側の行の
            // `w:trHeight` やセルの `w:gridSpan` は読み手の変数に
            // 残っているので、消さないと中の表の最初の行がそれを
            // 受け継ぐ。省力化の事業計画書は、外側の行の高さ 7222
            // twip(127mm)を中の表の見出しの行が受け継いで、
            // その見出しだけで 1 頁を使っていた
            self.row_twips = None;
            self.row_exact = false;
            self.row_keep = false;
            self.row_header = false;
            self.row_grid_before = 0;
            self.row_grid_after = 0;
            self.cell_span = 0;
            self.cell_vmerge = VMerge::None;
            self.cell_valign = None;
            self.cell_shade = None;
            self.cell_shade_kept = None;
            self.cell_borders = typeset::CellBorders::default();
            self.cell_mar = None;
            self.cell_fit = false;
        }
        let mut nb = TblBuild::default();
        nb.src_start = start_pos;
        nb.marks.extend(self.pending_marks.drain(..).map(|mark| typeset::TableMark {
            at: typeset::TableAt::Before,
            mark,
        }));
        self.stack.push(nb)
    }

    /// `w:p`
    fn start_para(&mut self, start_pos: usize) { self.p_src_start = Some(start_pos); self.para = Some(Vec::new()); self.para_fields.clear(); self.size_pt = None; self.font = None; self.mark_pt = None; self.mark_font = None; self.mark_fmt = CharFormat::default();
              // **The faces a run names are the run's own.**
              // `w:pPr/w:rPr/w:rFonts` describes the
              // paragraph mark (ECMA-376 17.3.1.29), so it
              // must not reach the next paragraph. The second
              // ticket of Word's "Scroll banner every day
              // card" names `w:eastAsia="Bookman Old Style"`
              // on its Title mark, and every paragraph after
              // it drew in Bookman where Word uses Cambria
              // (2026-09-20)
              self.font_ea = None; self.font_latin = None; self.hint_ea = false;
              self.fmt = CharFormat::default(); self.align = Align::default();
              self.align_itta = false;
              self.tab_stops.clear();
              self.tab_clears.clear();
              self.frame_pr = None;
              self.ind_chars = None;
              self.first_line_chars = None;
              self.list = ListKind::default(); self.indent = 0; self.first_line = 0;
              // **左の字下げ(twip)も段落ごとに戻します。** 戻さないと、
              // `w:ind` の無い次の段落まで同じ字下げが付いたままに
              // なります(2026-09-08、Word と並べて見つけた。
              // 「以上」と問い合わせの行が 20mm 右へずれていた)
              self.left_twips = 0;
              self.right_twips = 0;
              self.list_id = None;
              self.list_off = false;
              self.list_no_tab = false;
              self.list_color = None;
              self.list_size_pt = None;
              self.list_jc = 0.0;
              self.line_spacing = 0.0;
              self.line_itta = false;
              self.line_pt = None;
              self.no_grid = None;
              (self.auto_space_de, self.auto_space_dn) = (None, None);
              self.pflags = typeset::ParaFlags::default();
              self.ind_itta = false;
              self.space_before_pt = 0.0;
              self.space_after_pt = 0.0;
              self.auto_before = None;
              self.auto_after = None;
              self.before_itta = false;
              self.after_itta = false;
              self.page_break_before = std::mem::take(&mut self.tsugi_kaipeji);
              // `w:keepNext` and `w:widowControl` belong to the paragraph
              // that states them (ECMA-376 17.3.1.15, 17.3.1.44). They
              // were not reset here, so every paragraph after one that
              // had them read as having them too; found when saving
              // started to write them (2026-10-21)
              self.keep_next = None;
              self.keep_lines = None;
              self.contextual = None;
              self.widow_control = None;
              self.shade = None; self.boxed = false;
              self.para_border = typeset::ParaBorder::default();
              self.pstyle = ParaStyle::Body; self.pstyle_id = None; self.ilvl = 0; self.ilvl_seen = false;
              self.para_comments.clear();
              self.para_cmt_ids.clear();
              self.cmt_starts.clear();
              self.cmt_ends.clear();
              self.para_rev = typeset::ParaRev::default();
              // The marks that waited between blocks sit before this paragraph
              self.para_marks = std::mem::take(&mut self.pending_marks);
              self.dropcap = false; }

    /// `w:numId`
    fn start_number(&mut self, g: &Given<'_>, e: &BytesStart<'_>) {
        let n: Option<u32> = attr(e, "val").and_then(|v| v.parse().ok());
        self.list_id = n.filter(|n| *n > 0);
        self.list_off = n == Some(0);
        // 段の字下げ(numbering.xml の `w:ind`)を既定として当てる。
        // 段落自身の `w:ind` は後に来るので、あれば上書きされる
        if let Some((left, hang, no_tab)) = n.and_then(|n| g.sagari.get(&(n, self.ilvl)).copied()) {
            self.left_twips = left;
            self.first_line = -hang;
            self.list_no_tab = no_tab;
        }
        // **文書が決めた印を先に引きます**(2026-08-31)。
        // 無い docx は今までどおり numId の決め打ちです
        self.list_text = n.and_then(|n| g.shirushi.get(&(n, self.ilvl)).cloned()).map(
            |(t, kazu, iro, katachi)| {
                self.list = if kazu { ListKind::Number } else { ListKind::Bullet };
                self.list_color = iro.color;
                self.list_size_pt = iro.size_pt;
                self.list_jc = iro.jc;
                self.list_fmt = Some(katachi);
                t
            },
        );
        // A list of ours that came from a multilevel tile of the gallery is
        // that preset again (its levels count and look as the gallery shows)
        if let Some((pid, ..)) = n.and_then(|n| g.shirushi.get(&(n, PRESET_KEY))) {
            self.list_id = n.zip(pid.parse::<u8>().ok()).map(|(n, id)| typeset::preset_list_id(id, n));
        }
        if self.list_text.is_none() {
            self.list = match n {
                Some(2) => ListKind::Number,
                Some(0) | None => ListKind::None,
                _ => ListKind::Bullet,
            };
        }
    }

    /// `w:top`, `w:bottom`, `w:left`, `w:right`, `w:between`
    fn start_side(&mut self, e: &BytesStart<'_>, n: &[u8]) {
        // The pen of the side as stated, `none` included (CT_PBdr order:
        // top, left, bottom, right, between)
        let at = match n {
            b"top" => 0,
            b"left" => 1,
            b"bottom" => 2,
            b"right" => 3,
            _ => 4,
        };
        self.para_border.pens[at] = border_pen(e);
        if !matches!(attr(e, "val").as_deref(), Some("none") | Some("nil")) {
            self.boxed = true;
            let b = &mut self.para_border;
            // `w:space` は pt そのもの、`w:sz` は 1/8 pt
            if let Some(v) = attr(e, "space").and_then(|v| v.parse::<f32>().ok()) {
                b.space_pt = b.space_pt.max(v);
            }
            if let Some(v) = attr(e, "sz").and_then(|v| v.parse::<f32>().ok()) {
                b.w_pt = b.w_pt.max(v / 8.0);
            }
            match local(e.name().as_ref()) {
                b"top" => b.top = true,
                b"bottom" => b.bottom = true,
                b"left" => b.left = true,
                b"right" => b.right = true,
                _ => b.between = true,
            }
        }
    }

    /// `w:r`
    fn start_run(&mut self) {
        // **A run's direct formatting is its own `w:rPr`**
        // (ECMA-376 17.3.2). Only the size was put back at
        // each run, so a run with no `w:rPr` kept the one
        // before it: the paragraph under EXECUTIVE SUMMARY
        // in Word's business plan template 8989d4b5 gives
        // `<w:rStyle w:val="Bold"/>` to its first run
        // alone, and we drew the whole paragraph bold
        // (2026-09-21 発注者)
        self.run_rpr_xml.clear();
        self.rpr_depth = 0;
        self.size_pt = None;
        self.font = None;
        self.font_ea = None;
        self.font_latin = None;
        self.fmt = CharFormat::default();
        // **rPr の無い run にもリンクは掛かる** — 掛かりを
        // 決めるのは囲み(w:hyperlink)で、run の書式ではない。
        // `w:sdt` も同じで、囲みが決めます
        self.fmt.sdt = self.sdt_cur.clone();
        self.fmt.sdt_raw = cur_sdt_raw(&self.sdt_frames);
        self.fmt.link = self.cur_link.clone();
        self.fmt.link_attrs = self.cur_link_attrs.clone();
        self.fmt.rev = self.cur_ins.clone();
    }

    /// `w:sectPr`
    fn start_section(&mut self, g: &Given<'_>, r: &mut Reader<&[u8]>, e: &BytesStart<'_>, start_pos: usize) {
        // 節の設定。用紙・余白のほか、ヘッダーの参照も入っている。
        // **理解はしないが捨てない**(捨てると保存で用紙設定と
        // ヘッダーが消える)。寸法だけは読んで組版に使う。
        //
        // docx は節を**2か所に書き分ける**:
        //   * 途中の節 … その節の最後の段落の `w:pPr` の中
        //   * 最後の節 … `w:body` の直下(段落の外)
        // 段落の中に居るかどうかがそのまま見分けになる
        let name = e.name().to_owned();
        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
            let end = r.buffer_position() as usize;
            let raw = &g.xml[start_pos..end];
            if self.para.is_some() {
                // 途中の節の区切り。段落に持たせて保存で返します
                // (以前はここで doc.sect_raw を上書きしていて、
                // 区切りごと保存で消えていました)。
                // 原文・用紙の寸法・改ページするかを一緒に持ちます。
                // 改ページするかは、ここでは決められません。
                // docx の `w:type` は「この sectPr で終わる節の
                // 始め方」なので、この区切りの後で改ページするかは
                // 1つ後の sectPr を読まないと分かりません。
                // 本文を読み終えてから [`section_starts`] で埋めます
                self.para_sect = Some(typeset::SectionBreak {
                    raw: raw.to_string(),
                    page: parse_sect(raw),
                    continuous: false,
                    hf: Default::default(),
                });
                self.rep.note("節の区切り(用紙ごと組み直す。保存でも残る)");
            } else {
                // 最後の節。用紙・ヘッダーの参照はここから読む
                self.doc.page = Some(parse_sect(raw));
                self.doc.sect_raw = Some(raw.to_string());
            }
            self.last_pos = end;
        }
    }

    /// `w:oMath`, `w:oMathPara`
    fn start_math(&mut self, g: &Given<'_>, r: &mut Reader<&[u8]>, e: &BytesStart<'_>, start_pos: usize) {
        let name = e.name().to_owned();
        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
            let end = r.buffer_position() as usize;
            let raw = &g.xml[start_pos..end];
            // **表示用: OMML を LaTeX に直す。** 原文の控えとは
            // 別に、組める形にした物を段落に置きます。こちらは
            // LaTeX を typst で組めるので、これで数式が絵として
            // 出ます(bytes は空のまま — 組むのは表示する側)
            if let Some(tex) = typeset::omml::to_latex(raw) {
                let off = self.para.as_ref().map_or(0, |ps: &Vec<Run>| {
                    ps.iter().map(|r| r.text.len()).sum::<usize>()
                }) + self.cur.len();
                self.images.push(typeset::InlineImage {
                    bytes: std::sync::Arc::new(Vec::new()),
                    w_mm: 0.0,
                    h_mm: 0.0,
                    tex: Some(tex),
                    src: None,
                    off,
                    shape: None,
                    fill: None,
                    parts: Vec::new(),
                    valign: Default::default(),
                });
            }
            match carry_math(raw, &self.ns_decls) {
                // 段落の並びの中の位置は失われ、段落の頭に寄る
                // (画像と同じ、正直な限界)。文そのものは残る
                Some(carried) => {
                    self.anchors.push(carried);
                    self.rep.note("数式(段落の頭に寄るが、保存で残る)");
                }
                None => {
                    // 出どころの分からない接頭辞。壊れた XML を
                    // 書くより、落として報告する方がまし
                    self.rep.note("数式(接頭辞が解決できず、保存で失われる)");
                }
            }
            self.last_pos = end;
        }
    }

    /// `w:drawing`, `w:pict`, `w:object`, `w:AlternateContent`, `w:AlternateContent`
    fn start_drawing(&mut self, g: &Given<'_>, r: &mut Reader<&[u8]>, e: &BytesStart<'_>, n: &[u8], start_pos: usize) {
        // **理解はしないが、捨てない。** 原文を丸ごと控えて保存で返す。
        // 部分木は読み飛ばす — 中の a:t(図形の文字)を本文に
        // 混ぜないため(以前はここから本文へ漏れていた)
        let alt = (n == b"AlternateContent")
            .then(|| picture_alt_parts(&g.xml[start_pos..]))
            .flatten();
        let name = e.name().to_owned();
        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
            let end = r.buffer_position() as usize;
            let whole = &g.xml[start_pos..end];
            // What is drawn from: the Choice, else the Fallback
            let shown: Vec<&str> = match &alt {
                Some((_, c, f)) => std::iter::once(c.as_str()).chain(f.as_deref()).collect(),
                None => vec![whole],
            };
            let raw = whole;
            // 原文が使う接頭辞の宣言を、包む run に付ける。
            // 付けないと保存した XML が「未宣言の接頭辞」で壊れる
            // 表示用: 画像の実体と大きさが分かれば拾う
            // SmartArt with a drawing part: the shapes Word laid out, shown from
            // a display copy (the original is what a save writes)
            let shown_image = shown.iter().find_map(|sh| {
                diagram_image(sh, g.media).or_else(|| image_of_in(sh, g.media, self.stack.is_empty()))
            });
            if let Some(mut im) = shown_image {
                // **字の中のどこに居るか**を覚えます。
                // 段落の頭に在る絵は行の中に置きます
                // (a floating picture keeps usize::MAX: it has no place in the text)
                if im.off != usize::MAX {
                    im.off = self.para.as_ref().map_or(0, |ps: &Vec<Run>| {
                        ps.iter().map(|r| r.text.len()).sum::<usize>()
                    }) + self.cur.len();
                }
                self.images.push(im);
            }
            // a group draws several pictures in one drawing
            self.images.extend(group_pictures(shown[0], g.media));
            match wrap_with_ns(&format!("{}{raw}", self.run_rpr_xml), &self.ns_decls).map(|x| sdt_around(x, &self.sdt_frames)) {
                Some(wrapped) => {
                    // where in the text a floating drawing stands (Word counts a
                    // vertical position from the line that holds it)
                    let off = self.para.as_ref().map_or(0, |ps: &Vec<Run>| ps.iter().map(|r| r.text.len()).sum::<usize>()) + self.cur.len();
                    if off > 0 && wrapped.contains("<wp:anchor ") {
                        self.anchor_offs.insert(wrapped.clone(), off);
                    }
                    self.anchors.push(wrapped);
                    self.rep.note("画像・図形(保存では残る)");
                }
                None => {
                    // 出どころの分からない接頭辞。壊れたXMLを書くより
                    // 落として報告する方がまし
                    self.rep.note("画像・図形(接頭辞が解決できず、保存で失われる)");
                }
            }
            self.last_pos = end;
        }
    }

    /// `w:sdtContent`
    fn start_control_content(&mut self, g: &Given<'_>) {
        // ここから中身。以後の run に欄の印が付く
        self.sdt_cur = self.sdt_now.take().map(Box::new);
        if let Some(f) = self.sdt_frames.last_mut() {
            f.cur = self.sdt_cur.clone();
        }
        // A plain control that holds whole paragraphs goes on the paragraphs
        if self.para.is_none() {
            let at = self.sdt_frames.last().map_or(0, |f| f.start);
            if block_sdt_of_paragraphs(&g.xml[at..]) {
                if let Some(f) = self.sdt_frames.last_mut() {
                    if let Some(pr) = f.pr.take() {
                        self.sdt_uid += 1;
                        let raw = std::sync::Arc::new(typeset::SdtRaw {
                            uid: self.sdt_uid,
                            pr,
                            end_pr: f.end_pr.take(),
                            snapshot: self.sdt_cur.as_deref().cloned(),
                            outer: None,
                            block: true,
                            holds: 0,
                        });
                        f.block = Some(raw.clone());
                        f.raw = Some(raw.clone());
                        self.pending_sdt_open.push(raw);
                    }
                }
            }
        }
        // A control around whole cells (in a `w:tr`) or whole rows (in a `w:tbl`)
        // goes on the cells
        if self.para.is_none() {
            let holds = match self.stack.last() {
                Some(b) if b.in_row && !b.in_cell => 1u8,
                Some(b) if !b.in_row && !b.in_cell => 2u8,
                _ => 0,
            };
            if holds > 0 {
                if let Some(f) = self.sdt_frames.last_mut() {
                    if let Some(pr) = f.pr.take() {
                        self.sdt_uid += 1;
                        let raw = std::sync::Arc::new(typeset::SdtRaw {
                            uid: self.sdt_uid,
                            pr,
                            end_pr: f.end_pr.take(),
                            snapshot: self.sdt_cur.as_deref().cloned(),
                            outer: None,
                            block: true,
                            holds,
                        });
                        f.block = Some(raw.clone());
                        f.raw = Some(raw.clone());
                        self.pending_cell_sdt.push(raw);
                    }
                }
            }
        }
        // A control inside a paragraph is kept as the file wrote it
        if self.para.is_some() {
            let outer = cur_sdt_raw(&self.sdt_frames);
            if let Some(f) = self.sdt_frames.last_mut() {
                if let Some(pr) = f.pr.take() {
                    self.sdt_uid += 1;
                    f.raw = Some(std::sync::Arc::new(typeset::SdtRaw {
                        uid: self.sdt_uid,
                        pr,
                        end_pr: f.end_pr.take(),
                        snapshot: self.sdt_cur.as_deref().cloned(),
                        outer,
                        block: false,
                        holds: 0,
                    }));
                }
            }
        }
    }

    /// `w:ins`, `w:moveTo`, `w:del`, `w:moveFrom`
    fn start_change(&mut self, g: &Given<'_>, r: &mut Reader<&[u8]>, e: &BytesStart<'_>, n: &[u8], start_pos: usize) {
        let kind = match n {
            b"ins" => typeset::RevKind::Ins,
            b"moveTo" => typeset::RevKind::MoveTo,
            b"del" => typeset::RevKind::Del,
            _ => typeset::RevKind::MoveFrom,
        };
        let holds_none = (self.in_ppr && self.in_rpr) || self.in_numpr || self.in_trpr;
        if holds_none {
            // The paragraph mark, numbering or row: no runs inside
            self.ins_stack.push(None);
            let rev = super::super::revision::revision_of(e, kind, String::new(), String::new());
            put_revision(rev, self.in_ppr, self.in_rpr, self.in_numpr, self.in_trpr, &mut self.fmt, &mut self.para_rev, &mut self.stack);
        } else if kind.adds_text() {
            self.ins_stack.push(Some(self.cur_ins.take()));
            self.cur_ins = Some(std::sync::Arc::new(
                super::super::revision::revision_of(e, kind, String::new(), String::new())));
        } else {
            let name = e.name().to_owned();
            if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                let end = r.buffer_position() as usize;
                let raw = &g.xml[start_pos..end];
                self.last_pos = end;
                match self.para.as_ref() {
                    Some(ps) => {
                        let off = ps.iter().map(|r| r.text.len()).sum::<usize>();
                        let rev = super::super::revision::revision_of(e, kind, String::new(), String::new());
                        self.para_rev.deleted.push(typeset::DelSpan {
                            off,
                            rev: std::sync::Arc::new(rev),
                            outer: self.cur_ins.clone(),
                            raw: carry_math(raw, &self.ns_decls),
                            runs: super::super::revision::deleted_runs(raw),
                        });
                        self.rep.note("変更履歴(削除された字。取り消し線で表示し、保存で残る)");
                    }
                    None => self.rep.note("変更履歴(段落の外の削除。保存で失われる)"),
                }
            }
        }
    }

    /// `w:ruby`
    fn start_ruby(&mut self, g: &Given<'_>, r: &mut Reader<&[u8]>, e: &BytesStart<'_>, start_pos: usize) {
        let name = e.name().to_owned();
        if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
            let end = r.buffer_position() as usize;
            let raw = &g.xml[start_pos..end];
            self.last_pos = end;
            let slice = |tag: &str| -> &str {
                let open = format!("<w:{tag}");
                let close = format!("</w:{tag}>");
                match (raw.find(&open), raw.find(&close)) {
                    (Some(a), Some(b)) if b > a => &raw[a..b],
                    _ => "",
                }
            };
            let rt = inner_texts(slice("rt"));
            let base_raw = slice("rubyBase").to_string();
            let base = inner_texts(&base_raw);
            // 基底の大きさは rubyBase の中の w:sz から
            let pt = base_raw
                .find("<w:sz ")
                .and_then(|i| {
                    base_raw[i..].find("w:val=\"").map(|j| i + j + 7)
                })
                .and_then(|s0| {
                    base_raw[s0..].find('"').and_then(|e2| {
                        base_raw[s0..s0 + e2].parse::<f32>().ok()
                    })
                })
                .map(|h| h / 2.0)
                .or(self.size_pt);
            if !base.is_empty() {
                if let Some(p) = self.para.as_mut() {
                    let mut f2 = self.fmt.clone();
                    // `w:rubyPr` and the `w:rt` run's `w:rPr`, as written
                    let between = |a: &str, b: &str, from: &str| -> String {
                        match (from.find(a), from.find(b)) {
                            (Some(i), Some(j)) if j > i => from[i..j + b.len()].to_string(),
                            _ => String::new(),
                        }
                    };
                    let rt_part = slice("rt");
                    let pr = between("<w:rubyPr", "</w:rubyPr>", raw);
                    let rt_rpr = between("<w:rPr", "</w:rPr>", rt_part);
                    f2.ruby_kept = (!rt.is_empty() && !pr.is_empty())
                        .then(|| Box::new(typeset::RubyKept { text: rt.clone(), pr, rt_rpr }));
                    f2.ruby = (!rt.is_empty()).then_some(rt);
                    // The face of the base run itself (`w:rFonts` in `w:rubyBase`), with its hint
                    let mut run_font = self.font.clone();
                    if let Some(i) = base_raw.find("<w:rFonts") {
                        let tag = base_raw[i..].split_once('>').map_or("", |(h, _)| h);
                        let one = format!("{}/>", tag.trim_end_matches('/'));
                        let mut rd = quick_xml::Reader::from_str(&one);
                        if let Ok(Event::Empty(fe)) = rd.read_event() {
                            let ea = attr(&fe, "eastAsia").filter(|s| !s.is_empty());
                            let latin = attr(&fe, "ascii").or_else(|| attr(&fe, "hAnsi")).filter(|s| !s.is_empty());
                            let hint = attr(&fe, "hint").as_deref() == Some("eastAsia");
                            f2.hint_ea = hint;
                            f2.fonts_kept = kept_attrs(&fe, RFONTS_ATTRS, None);
                            run_font = erabu_font(&base, &ea, &latin, hint).or(run_font);
                        }
                    }
                    p.push(Run {
                        text: base,
                        size_pt: pt,
                        font: run_font,
                        fmt: f2,
                    });
                }
            }
        }
    }

    /// `w:top`, `w:left`, `w:bottom`, `w:right`, `w:insideH`, `w:insideV`
    fn empty_side(&mut self, e: &BytesStart<'_>, n: &[u8]) {
        let hiku = !matches!(attr(e, "val").as_deref(), Some("nil") | Some("none"));
        if self.in_tbl_borders {
            if let Some(b) = self.stack.last_mut() {
                let bd = b.borders.get_or_insert_with(typeset::TableBorders::nashi);
                let i = match n {
                    b"top" => { bd.top = hiku; 0 }
                    b"left" => { bd.left = hiku; 1 }
                    b"bottom" => { bd.bottom = hiku; 2 }
                    b"right" => { bd.right = hiku; 3 }
                    b"insideH" => { bd.inside_h = hiku; 4 }
                    _ => { bd.inside_v = hiku; 5 }
                };
                b.border_edges |= 1 << i;
                bd.pens[i] = border_pen(e);
                // The edge's width and colour, as for a cell's
                // edge below. The header table of Word's tensho
                // letter ends in a 2.25pt purple bottom edge
                // here, drawn 0.5pt black (2026-09-29)
                if hiku {
                    let sz = attr(e, "sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                    let hon: f32 = match attr(e, "val").as_deref() {
                        Some("double") => 3.0,
                        Some("triple") => 5.0,
                        _ => 1.0,
                    };
                    bd.pt[i] = sz / 8.0 * hon;
                    bd.rgb[i] = attr(e, "color")
                        .filter(|v| v != "auto")
                        .and_then(|v| typeset::hex3(&v));
                }
            }
        } else {
            // Width in pt. `w:sz` counts eighths of a point for the
            // line itself (ECMA-376 17.3.4 / 17.18.2 ST_Border); a
            // `double` border is two such lines with a gap of the
            // same width, `triple` three, so the space they take is
            // 3 and 5 times `sz`. Word grows the row by that space
            // (2026-09-19, measured on the Nagoya loan form: a
            // `double` sz=4 edge took 1.5pt, its lines 1pt apart)
            let sz = attr(e, "sz").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            let hon: u8 = match attr(e, "val").as_deref() {
                Some("double") => 2,
                Some("triple") => 3,
                _ => 1,
            };
            let pt = sz / 8.0 * (2 * hon - 1) as f32;
            // The edge's colour (`w:color`, ECMA-376 17.4.67);
            // `auto` is black
            let iro = attr(e, "color")
                .filter(|v| v != "auto")
                .and_then(|v| typeset::hex3(&v));
            let pen = border_pen(e);
            match n {
                b"top" => {
                    self.cell_borders.top = Some(hiku);
                    self.cell_borders.top_pt = if hiku { pt } else { 0.0 };
                    self.cell_borders.top_lines = hon;
                    self.cell_borders.top_rgb = iro;
                    self.cell_borders.pens[0] = pen;
                }
                b"left" => {
                    self.cell_borders.left = Some(hiku);
                    self.cell_borders.left_pt = if hiku { pt } else { 0.0 };
                    self.cell_borders.left_lines = hon;
                    self.cell_borders.left_rgb = iro;
                    self.cell_borders.pens[1] = pen;
                }
                b"bottom" => {
                    self.cell_borders.bottom = Some(hiku);
                    self.cell_borders.bottom_pt = if hiku { pt } else { 0.0 };
                    self.cell_borders.bottom_lines = hon;
                    self.cell_borders.bottom_rgb = iro;
                    self.cell_borders.pens[2] = pen;
                }
                b"right" => {
                    self.cell_borders.right = Some(hiku);
                    self.cell_borders.right_pt = if hiku { pt } else { 0.0 };
                    self.cell_borders.right_lines = hon;
                    self.cell_borders.right_rgb = iro;
                    self.cell_borders.pens[3] = pen;
                }
                _ => {}
            }
        }
    }

    /// `w:p`
    fn empty_para(&mut self) {
        self.rep.paragraphs += 1;
        // The line height is left unsaid, so the default
        // paragraph style decides it (ECMA-376 17.3.1.33).
        // A fixed 1.0 here blocked that: Word's ATS resume
        // has Normal at `w:line="320" w:lineRule="exact"`,
        // and its empty paragraphs came out 12.9pt instead
        // of 16pt, which walked the page up by 25pt by the
        // last line (2026-09-21)
        let p = Paragraph {
            runs: vec![Run {
                text: String::new(),
                size_pt: None,
                font: None,
                fmt: Default::default(),
            }],
            // The marks that waited for a block sit before this paragraph
            bookmarks: std::mem::take(&mut self.pending_marks),
            ..Default::default()
        };
        match self.stack.last_mut() {
            Some(b) => b.cell.push(p),
            None => self.doc.push_para(p),
        }
    }

    /// `w:br`
    fn empty_line_break(&mut self, e: &BytesStart<'_>) {
        if attr(e, "type").as_deref() == Some("page") {
            // **段落の頭の改ページは、その段落を新しい紙から始める**
            // (2026-09-09)。`<w:p><w:r><w:br w:type="page"/></w:r>
            // <w:r><w:t>別紙５</w:t></w:r></w:p>` の形で、Word は
            // 「別紙５」を次の紙の頭に置く。次の段落に回すと
            // 「別紙５」だけが前の紙の尻に残る(厚労省の研究報告)
            let atama = self.para.as_ref().is_some_and(|p| p.iter().all(|r| r.text.trim().is_empty()));
            if atama {
                self.page_break_before = true;
                self.br_kara = true;
            } else {
                self.tsugi_kaipeji = true;
            }
        } else if attr(e, "type").as_deref() == Some("column") {
            if self.para.as_ref().is_some_and(|p| p.iter().all(|r| r.text.trim().is_empty())) {
                self.column_break_before = true;
            } else {
                self.column_break_next = true;
            }
        } else if let Some(p) = self.para.as_mut() {
            p.push(Run {
                text: "\n".into(),
                size_pt: self.size_pt,
                font: self.font.clone(),
                fmt: self.fmt.clone(),
            });
        }
    }

    /// `w:numId`
    fn empty_number(&mut self, g: &Given<'_>, e: &BytesStart<'_>) {
        let n: Option<u32> = attr(e, "val").and_then(|v| v.parse().ok());
        self.list_id = n.filter(|n| *n > 0);
        self.list_off = n == Some(0);
        // 段の字下げ(numbering.xml の `w:ind`)を既定として当てる。
        // 段落自身の `w:ind` は後に来るので、あれば上書きされる
        if let Some((left, hang, no_tab)) = n.and_then(|n| g.sagari.get(&(n, self.ilvl)).copied()) {
            self.left_twips = left;
            self.first_line = -hang;
            self.list_no_tab = no_tab;
        }
        // **文書が決めた印を先に引きます**(2026-08-31)。
        // 無い docx は今までどおり numId の決め打ちです
        self.list_text = n.and_then(|n| g.shirushi.get(&(n, self.ilvl)).cloned()).map(
            |(t, kazu, iro, katachi)| {
                self.list = if kazu { ListKind::Number } else { ListKind::Bullet };
                self.list_color = iro.color;
                self.list_size_pt = iro.size_pt;
                self.list_jc = iro.jc;
                self.list_fmt = Some(katachi);
                t
            },
        );
        // A list of ours that came from a multilevel tile of the gallery is
        // that preset again (its levels count and look as the gallery shows)
        if let Some((pid, ..)) = n.and_then(|n| g.shirushi.get(&(n, PRESET_KEY))) {
            self.list_id = n.zip(pid.parse::<u8>().ok()).map(|(n, id)| typeset::preset_list_id(id, n));
        }
        if self.list_text.is_none() {
            self.list = match n {
                Some(2) => ListKind::Number,
                Some(0) | None => ListKind::None,
                _ => ListKind::Bullet,
            };
        }
    }

    /// `w:top`, `w:bottom`, `w:left`, `w:right`, `w:between`
    fn empty_side_2(&mut self, e: &BytesStart<'_>, n: &[u8]) {
        // The pen of the side as stated, `none` included (CT_PBdr order:
        // top, left, bottom, right, between)
        let at = match n {
            b"top" => 0,
            b"left" => 1,
            b"bottom" => 2,
            b"right" => 3,
            _ => 4,
        };
        self.para_border.pens[at] = border_pen(e);
        if !matches!(attr(e, "val").as_deref(), Some("none") | Some("nil")) {
            self.boxed = true;
            let b = &mut self.para_border;
            // `w:space` は pt そのもの、`w:sz` は 1/8 pt
            if let Some(v) = attr(e, "space").and_then(|v| v.parse::<f32>().ok()) {
                b.space_pt = b.space_pt.max(v);
            }
            if let Some(v) = attr(e, "sz").and_then(|v| v.parse::<f32>().ok()) {
                b.w_pt = b.w_pt.max(v / 8.0);
            }
            match local(e.name().as_ref()) {
                b"top" => b.top = true,
                b"bottom" => b.bottom = true,
                b"left" => b.left = true,
                b"right" => b.right = true,
                _ => b.between = true,
            }
        }
    }

    /// `w:commentReference`
    fn empty_comment(&mut self, g: &Given<'_>, e: &BytesStart<'_>, start_pos: usize) {
        match attr(e, "id").and_then(|i| g.cmts.get(&i)) {
            Some(c) => {
                let mut c = c.clone();
                if let (Some(id), Some(runs)) = (attr(e, "id"), self.para.as_ref()) {
                    // The range of the comment inside this paragraph: from where it
                    // started (the start of the paragraph when it started in an
                    // earlier one) to where it ended
                    let now = runs.iter().map(|r| r.text.len()).sum::<usize>();
                    let s = self.cmt_starts.get(&id).copied().unwrap_or(0);
                    let e2 = self.cmt_ends.get(&id).copied().unwrap_or(now);
                    if s < e2 {
                        c.range = Some((s, e2));
                    }
                }
                let id = attr(e, "id").unwrap_or_default();
                self.para_cmt_ids.push((id.parse().unwrap_or(u64::MAX), self.para_comments.len()));
                self.para_comments.push(c)
            }
            None => {
                if self.para.is_some() {
                    let raw = &g.xml[start_pos..self.last_pos];
                    self.anchors.push(format!("<w:r>{}</w:r>", raw.trim()));
                    self.rep.note("しおり・コメントの印(段落の頭に寄るが、保存で残る)");
                }
            }
        }
    }

    /// `w:sdt`
    fn end_control(&mut self) {
        self.sdt_depth = self.sdt_depth.saturating_sub(1);
        if let Some(f) = self.sdt_frames.pop() {
            if let Some(raw) = f.block.as_ref().filter(|r| r.holds > 0) {
                if f.taken {
                    // The last cell read carries the end
                    let last = match self.stack.last_mut() {
                        Some(b) if raw.holds == 1 => b.row.last_mut(),
                        Some(b) => b.rows.last_mut().and_then(|r| r.last_mut()),
                        None => None,
                    };
                    if let Some(c) = last {
                        if raw.holds == 1 { c.sdt.close += 1 } else { c.sdt.close_row += 1 }
                    }
                } else {
                    self.pending_cell_sdt.retain(|r| r.uid != raw.uid);
                }
            } else if let Some(raw) = f.block {
                if f.taken {
                    // The last paragraph read carries the end
                    let last = match self.stack.last_mut() {
                        Some(b) => b.cell.last_mut(),
                        None => match self.doc.blocks.last_mut() {
                            Some(Block::Para(p)) => Some(p),
                            _ => None,
                        },
                    };
                    if let Some(p) = last {
                        p.sdt_close += 1;
                    }
                } else {
                    // No paragraph of it was kept: nothing to end
                    self.pending_sdt_open.retain(|r| r.uid != raw.uid);
                }
            }
        }
        // Back in the control around this one: what it showed the app
        if let Some(f) = self.sdt_frames.last() {
            self.sdt_cur = f.cur.clone();
        }
        if self.sdt_depth == 0 {
            self.sdt_cur = None;
            self.sdt_now = None;
        }
    }

    /// `w:p`
    fn end_para(&mut self, g: &Given<'_>) {
        // decided before the fields below take `images` and `anchors`
        let karappo = self.images.is_empty() && self.anchors.is_empty();
        // nothing of this paragraph's own drawings sits in the
        // line: every one of them floats
        let uku = !karappo
            && self.images.iter().all(|im| im.off == usize::MAX)
            && self.anchors.iter().all(|a| {
                (a.contains("<wp:anchor") && (a.contains("<wp:wrapNone") || wraps_text(a)))
                    || a.contains("position:absolute")
            });
        if let Some(runs) = self.para.take() {
            self.rep.runs += runs.len();
            self.rep.paragraphs += 1;
            // **改ページだけの段落**(`<w:p><w:r><w:br w:type="page"/></w:r></w:p>`)は
            // 次の段落を新しい紙から始める。Word はこの段落の空の行を新しい紙の
            // 頭に置かない(法務局の記載例で測った)。字のある段落の頭の改ページは
            // その段落から(厚労省の「別紙５」)
            if self.br_kara && runs.iter().all(|r| r.text.trim().is_empty()) {
                self.page_break_before = false;
                self.keep_next = None;
                self.keep_lines = None;
                self.contextual = None;
                // `widow_control` stays: one line has nothing to keep apart, and the
                // file said it (17.3.1.44)
                self.tsugi_kaipeji = true;
            }
            self.br_kara = false;
            self.fr.paragraph_closed();
            let mut p = Paragraph { hidden_head: 0, line_drawn_pt: None, odf_empty_face: None, odf_empty_span: None, odf_label: None, odf_after_section: false, src: self.p_src_start.take().and_then(|a| verbatim_src(g.xml, a, self.last_pos, "w:p", g.pkg)), toc: self.fr.toc_paragraph(runs.iter().any(|r| !r.text.trim().is_empty())), fields: std::mem::take(&mut self.para_fields), rev: std::mem::take(&mut self.para_rev), align: self.align, raw_adoc: None, list_text: self.list_text.take(), list_fmt: self.list_fmt.take(),
                            anchors: std::mem::take(&mut self.anchors), anchor_offs: std::mem::take(&mut self.anchor_offs),
                sect: self.para_sect.take(),
                images: std::mem::take(&mut self.images),
                comments: {
                    self.para_cmt_ids.sort();
                    let mut cs: Vec<Option<Comment>> = std::mem::take(&mut self.para_comments).into_iter().map(Some).collect();
                    let v = std::mem::take(&mut self.para_cmt_ids).iter().filter_map(|(_, i)| cs.get_mut(*i).and_then(|c| c.take())).collect();
                    v
                },
                bookmarks: std::mem::take(&mut self.para_marks),
                page_break_before: self.page_break_before, column_break_before: std::mem::replace(&mut self.column_break_before, std::mem::take(&mut self.column_break_next)), keep_next: self.keep_next, keep_lines: self.keep_lines, contextual_spacing: self.contextual, mark: None, widow_control: self.widow_control, list: self.list,
                // An item of a list is as deep as its level says (`w:ilvl`, 17.9.3):
                // its indent is a place, not a level
                indent: if self.ilvl_seen && self.list != ListKind::None { self.ilvl } else { self.indent.max(self.ilvl) },
                list_level: self.ilvl_seen.then(|| typeset::ListLevel { level: self.ilvl, indent_at_read: if self.list != ListKind::None { self.ilvl } else { self.indent.max(self.ilvl) } }),
                left_twips: self.left_twips,
                right_twips: self.right_twips,
                list_id: if self.list == ListKind::None { None } else { self.list_id },
                list_off: self.list_off,
                list_no_tab: self.list_no_tab,
                list_color: self.list_color.take(),
                list_size_pt: self.list_size_pt.take(),
                list_gap_pt: 0.0, list_font: None, list_bold: false, list_jc: std::mem::take(&mut self.list_jc), outline_num: false,
                first_line_twips: self.first_line,
                first_line_chars: self.first_line_chars,
                align_itta: self.align_itta,
                tab_stops: std::mem::take(&mut self.tab_stops),
                line_spacing: self.line_spacing,
                line_itta: self.line_itta,
                line_pt: self.line_pt,
                no_grid: self.no_grid,
                auto_space_de: self.auto_space_de.take(),
                auto_space_dn: self.auto_space_dn.take(),
                flags: { let mut f = std::mem::take(&mut self.pflags); f.from_file = true; f },
                ind_itta: self.ind_itta, ind_chars: self.ind_chars.take(), tabs_itta: false, tab_clears: std::mem::take(&mut self.tab_clears), frame_pr: self.frame_pr.take(), cnf_style: self.cnf_style.take(), border_itta: false,
                space_before_pt: self.space_before_pt,
                space_after_pt: self.space_after_pt,
                auto_before: std::mem::take(&mut self.auto_before),
                auto_after: std::mem::take(&mut self.auto_after),
                before_itta: std::mem::take(&mut self.before_itta),
                after_itta: std::mem::take(&mut self.after_itta),
                nested: None,
                sdt_open: std::mem::take(&mut self.pending_sdt_open),
                sdt_close: 0,
                style: self.pstyle,
                style_id: self.pstyle_id.take(),
                shade: self.shade.take(), boxed: self.boxed,
                border: self.para_border,
                dropcap: false, dropcap_odf: None,
                images_new: Vec::new(), picture_swaps: Vec::new(),
                runs: if runs.is_empty() {
                // An empty paragraph is as high as its paragraph
                // mark, whose run properties sit in `w:pPr/w:rPr`
                // (ECMA-376 17.3.1.29). Word's resume has such a
                // paragraph at 14pt between two headings; at the
                // style's 10pt the row below ended 5.7pt too high
                // (2026-09-19)
                // (a paragraph whose only run holds an inline
                // drawing is not empty: its line is the run's)
                if karappo {
                    vec![Run { text: String::new(), size_pt: self.mark_pt.or(self.size_pt), font: self.mark_font.clone().or_else(|| self.font.clone()), fmt: self.mark_fmt.clone() }]
                } else if uku {
                    // Only a floating drawing (`wp:anchor` with
                    // `wp:wrapNone`). It sits outside the line
                    // (ECMA-376 20.4.2.3), so the line is the
                    // paragraph mark's. `None` lets the
                    // paragraph style say how big the mark is:
                    // the ticket template writes the run that
                    // carries the drawing at 2pt, and the table
                    // under it started 24pt too high (2026-09-20)
                    vec![Run { text: String::new(), size_pt: self.mark_pt, font: self.mark_font.clone(), fmt: self.mark_fmt.clone() }]
                } else {
                    vec![Run { text: String::new(), size_pt: self.size_pt, font: self.font.clone(), fmt: Default::default() }]
                }
            } else { runs } };
            if let Some(m) = p.rev.mark_rpr.as_mut() {
                m.font_at = p.runs.first().and_then(|r| r.font.clone());
                m.size_at = p.runs.first().and_then(|r| r.size_pt);
            }
            // ドロップキャップの枠の段落は、次の段落の頭に合流する
            if self.dropcap && !p.runs.iter().all(|r| r.text.is_empty()) {
                self.pending_sdt_open = std::mem::take(&mut p.sdt_open);
                self.pending_cap = Some(p.runs);
                self.pending_cap_marks = std::mem::take(&mut p.bookmarks);
                self.pending_cap_fields = std::mem::take(&mut p.fields);
            } else {
                if let Some(mut cap) = self.pending_cap.take() {
                    // 頭の字の大きさは本文に合わせる(2.8倍は組むとき掛かる。
                    // 読んだ大きさのまま持つと保存のたびに育つ)
                    let body_pt = p.runs.first().and_then(|r| r.size_pt);
                    for r in &mut cap {
                        r.size_pt = body_pt;
                    }
                    // The marks of the paragraph move behind the cap
                    let cap_len: usize = cap.iter().map(|r| r.text.len()).sum();
                    for m in &mut p.bookmarks {
                        m.off += cap_len;
                        if m.off != 0 && m.place == typeset::MarkPlace::Before {
                            m.place = typeset::MarkPlace::In;
                        }
                    }
                    for d in &mut p.rev.deleted {
                        d.off += cap_len;
                    }
                    let mut marks = std::mem::take(&mut self.pending_cap_marks);
                    marks.append(&mut p.bookmarks);
                    p.bookmarks = marks;
                    p.sort_marks();
                    for m in &mut p.fields {
                        m.off += cap_len;
                    }
                    let mut fmarks = std::mem::take(&mut self.pending_cap_fields);
                    fmarks.append(&mut p.fields);
                    p.fields = fmarks;
                    p.sort_field_marks();
                    cap.extend(p.runs);
                    p.runs = cap;
                    p.dropcap = true;
                    // (two paragraphs of the file are one here)
                    p.src = None;
                }
                // The controls this paragraph starts have a paragraph now
                for o in &p.sdt_open {
                    for f in self.sdt_frames.iter_mut() {
                        if f.block.as_ref().is_some_and(|r| r.uid == o.uid) {
                            f.taken = true;
                        }
                    }
                }
                // 表のセルの中なら、そのセルへ。外なら本文へ
                match self.stack.last_mut() {
                    Some(b) => b.cell.push(p),
                    None => self.doc.push_para(p),
                }
            }
        }
    }

    /// `w:tbl`
    fn end_table(&mut self, g: &Given<'_>) {
        if let Some(b) = self.stack.pop() {
            let tb = Table { src: verbatim_src(g.xml, b.src_start, self.last_pos, "w:tbl", g.pkg),
                rows: b.rows,
                external: None,
                // **docx の既定は「引かない」です。** 表も
                // スタイルも何も言っていない表に、Word は
                // 罫線を引きません。四方に引くのは AsciiDoc
                // の表の決めで、docx には合いません
                // (2026-08-30)。スタイルが言っていれば
                // 後で [`hyou_no_kei`] が上書きします
                borders: b.borders.unwrap_or_else(typeset::TableBorders::nashi),
                style_borders_unset: b.borders.is_none(),
                html_div: None,
                // Filled in by [`hyou_no_kei`] when the style has borders
                read_borders: (b.border_edges != 0x3F)
                    .then(|| b.borders.unwrap_or_else(typeset::TableBorders::nashi)),
                style_edges: if b.borders.is_some() { 0x3F & !b.border_edges } else { 0 },
                col_mm: b.col_mm,
                width_mm: b.width_mm,
                // どの行にも指定が無ければ、持たないのと同じ
                row_mm: if b.row_mm.iter().all(|h| *h <= 0.0) {
                    Vec::new()
                } else {
                    b.row_mm
                },
                row_exact: if b.row_exact.iter().any(|x| *x) { b.row_exact } else { Vec::new() },
                row_keep: if b.row_keep.iter().any(|x| *x) { b.row_keep } else { Vec::new() },
                shd_raw: b.shd_raw,
                ind_stated: b.ind_twips.is_some(),
                row_jc: if b.row_jc.iter().any(|x| x.is_some()) { b.row_jc } else { Vec::new() },
                row_hrule: if b.row_hrule.iter().any(|x| *x != 0) { b.row_hrule } else { Vec::new() },
                row_pr_ex: if b.row_pr_ex.iter().any(|x| !x.is_empty()) { b.row_pr_ex } else { Vec::new() },
                row_pr_raw: if b.row_pr_raw.iter().any(|x| !x.is_empty()) { b.row_pr_raw } else { Vec::new() },
                // 役割は `.sheet.adoc` の印なので docx には無い
                role: None,
                // docx は幅を mm で持つので、割合は空のまま
                col_ratio: Vec::new(),
                header_row: b.header_row,
                // docx の表は題を持たない
                title: None,
                title_para: None,
                style: b.style,
                look: b.look,
                cell_mar_mm: b.cell_mar_mm,
                cell_mar_sides: b.cell_mar_sides,
                align: b.align,
                fixed_layout: b.fixed_layout,
                width_pct: b.width_pct,
                rel_width_pct: None,
                width_stated: b.width_stated,
                alt_title: b.alt_title,
                alt_descr: b.alt_descr,
                marks: b.marks,
                revs: b.revs,
                bidi_visual: b.bidi_visual,
                // **`w:tblInd` はここでは原文のまま**(mm に
                // 直すだけ)です。セルの余白を引く補正は
                // 設定を読める [`tblind_wo_naosu`] でします
                indent_mm: b.ind_twips.map(twip_mm).unwrap_or(0.0),
                // Nothing is taken off a table's `w:tblInd` here; the top level
                // tables of an older document get the margin that
                // [`tblind_wo_naosu`] takes off, once the compatibility mode
                // is known
                indent_shift_mm: b.ind_twips.map(|_| 0.0),
                float_y_mm: b.float_y,
                float_x: b.float_x,
                // `w:tblOverlap` counts only for a floating table (17.4.56)
                float_pos: b.float_pos.map(|mut f| {
                    f.no_overlap = b.overlap_never;
                    f
                }),
            };
            let mut tb = tb;
            // The width the grid gives each cell that stated one
            for row in &mut tb.rows {
                let mut ci = 0usize;
                for cell in row.iter_mut() {
                    let mm: f32 = (0..cell.span()).filter_map(|k| tb.col_mm.get(ci + k)).sum();
                    if let Some(t) = cell.tcw.as_mut() {
                        t.1 = (mm * 1440.0 / 25.4).round().max(1.0) as i32;
                    }
                    ci += cell.span();
                }
            }
            if self.stack.is_empty() {
                self.doc.blocks.push(Block::Table(tb));
            } else if let Some(outer) = self.stack.last_mut() {
                // **入れ子の表は、外側のセルの中に「表を持つ段落」
                // として置く**(2026-09-09。`Paragraph::nested`)。
                // 前は本文の流れに出していたので中身が外側の表の
                // 前に出て順が狂い、その後は中の表のセルの段落を
                // 縦に並べていたので 35 列のスケジュール表が
                // 20 頁になっていた。組む所が中の表をセルの幅で組む
                outer.cell.push(Paragraph { nested: Some(Box::new(tb)), ..Default::default() });
                // 外側のセルと行の読みかけを戻す
                if let Some(sv) = outer.saved.take() {
                    self.cell_span = sv.span;
                    self.cell_vmerge = sv.vmerge;
                    self.cell_valign = sv.valign;
                    self.cell_shade = sv.shade;
                    self.cell_shade_kept = sv.shade_kept;
                    self.cell_borders = sv.borders;
                    self.cell_mar = sv.mar;
                    self.cell_fit = sv.fit;
                    self.row_grid_before = sv.grid_before;
                    self.row_grid_after = sv.grid_after;
                    self.row_twips = sv.row_twips;
                    self.row_exact = sv.row_exact;
                    self.row_keep = sv.row_keep;
                    self.row_header = sv.row_header;
                }
            }
        }
    }

    /// Text between elements
    pub fn text(&mut self, t: quick_xml::events::BytesText<'_>) {
        if self.in_text {
            self.cur.push_str(&t.unescape().unwrap_or_default());
        } else if self.in_instr {
            self.fr.instr_text(&t.unescape().unwrap_or_default());
        }
    }
}
