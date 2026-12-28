//! Reading the drawing part of a sheet (`xl/drawings/drawing1.xml`): the state between the
//! elements, and what each element does with it

use quick_xml::events::{BytesEnd, BytesText};

use super::*;

/// The cell, the offset in it and the size (EMU), and what stands there
type Anchored = (Pos, i64, i64, i64, i64, DrawKind);

/// A colour element being read: its base RRGGBB, whether it is the line's, and the transforms
/// (shade, tint, lumMod, lumOff) inside it so far
type Clr = Option<(String, bool, Vec<(String, f32)>)>;

/// The state of the reading: the anchor, the shape, the paragraph and the run that are open
#[derive(Default)]
pub(super) struct DrawingReader {
    /// Where the open anchor element starts
    pub anchor_start: usize,
    /// What was read
    pub out: Vec<Anchored>,
    /// The formula (OMML) of the box, in LaTeX
    math: Option<String>,
    /// The `mc:Fallback` beside a formula that was read is to be passed over
    fallback_wo_tobasu: bool,
    /// Where the event before this one ended (to cut the original text)
    pub last_pos: usize,
    /// The cell of `xdr:from`, and the offset in it (EMU)
    col: Option<u32>,
    row: Option<u32>,
    off_x: i64,
    off_y: i64,
    /// The size (`xdr:ext`, EMU)
    cx: Option<i64>,
    cy: Option<i64>,
    embed: Option<String>,
    prst: Option<String>,
    /// The adjust values (`a:avLst` of `a:prstGeom`)
    adj_list: Vec<(String, f32)>,
    /// The first `a:solidFill` is the fill, the one in `a:ln` the line
    fill: Option<String>,
    line: Option<String>,
    /// A colour of the shape being read; true: it is the line's
    clr: Clr,
    /// The line's preset dash (`a:prstDash`), None for solid
    dash: Option<String>,
    /// The line's ends (`a:headEnd`, `a:tailEnd`)
    ends: book::ends::LineEnds,
    /// The box's font came from an `a:ea` (East Asian) typeface; an ea wins over a latin one,
    /// since the forms are Japanese
    font_from_ea: bool,
    /// The text of the shape (`a:t`)
    text: String,
    in_t: bool,
    /// The format of the text box (from bodyPr, pPr and rPr)
    tfmt: book::TextFmt,
    /// The points of an `a:custGeom`
    pts: Vec<book::PathPoint>,
    /// In an `a:cubicBezTo`, and its points so far
    in_bez: bool,
    bez: Vec<(f32, f32)>,
    /// The next point begins a new outline (after an `a:moveTo`)
    next_starts: bool,
    sp_name: Option<String>,
    path_w: f32,
    path_h: f32,
    /// The `a:ext` of the shape's own `a:xfrm`. A `a:path` without `w` / `h` (default 0,
    /// ECMA-376 20.1.9.15 and the `default="0"` in dml-main.xsd) is drawn in these units
    sp_ext: Option<(f32, f32)>,
    has_custom: bool,
    /// Where the `a:custGeom` being read starts, and the free form it is
    custom_at: usize,
    free: Option<(Vec<book::PathPoint>, bool)>,
    in_from: bool,
    /// In `xdr:to`. The size of a twoCellAnchor comes from its two cells, not from `a:ext`
    /// (unless `editAs` is oneCell or absolute)
    in_to: bool,
    to_col: Option<u32>,
    to_row: Option<u32>,
    to_off_x: i64,
    to_off_y: i64,
    to_cells: bool,
    in_ln: bool,
    in_sp: bool,
    /// Inside or after a picture (`xdr:pic`), whose cut and turn are read
    in_pic: bool,
    crop: [f32; 4],
    /// `clientData@fPrintsWithSheet="0"`: the object stands on the screen alone
    no_print: bool,
    /// The number of the group (`grpSp`), and where the child being read stands in it (EMU)
    in_grp: Option<u32>,
    ko_off: (i64, i64),
    /// The children of a group: each is put out by itself, at the end of the anchor
    grp_out: Vec<Anchored>,
    is_chart: bool,
    chart_rid: Option<String>,
    is_two: bool,
    /// An `absoluteAnchor` holds the object by a point on the sheet (`xdr:pos`, 20.5.2.1), not
    /// by a cell; it is kept as the first cell and an offset that runs past it
    is_abs: bool,
    /// A diagram frame (SmartArt) and the `r:dm` id of its data part
    is_smart: bool,
    is_slicer: bool,
    smart_dm: Option<String>,
    rot: f32,
    flip_h: bool,
    flip_v: bool,
    line_w: f32,
    alpha: Option<f32>,
    shadow: bool,
    /// In `a:effectLst`: its colours and alpha are not the fill's
    in_effect: bool,
    /// In the text body: the colours there are the letters', not the shape's fill
    in_body: bool,
    /// `xdr:style` (and `dsp:style`): which reference is open (0 none, 1 lnRef, 2 fillRef, 3
    /// effectRef, 4 fontRef), and whether it is idx 0 ("no line" / "no fill")
    in_style: bool,
    style_ref: u8,
    style_none: bool,
    /// Inside a run's `a:rPr` / `a:defRPr`, and whether a run already gave the text colour
    in_rpr: bool,
    run_clr: bool,
    /// In a run's `a:rPr`: the colours of its outline (`a:ln`) and of its fill, and the colour
    /// element being read. The letters take the outline colour when there is one, else the fill
    /// (text art is drawn as plain letters)
    rpr_ln_clr: Option<String>,
    rpr_fill: Option<String>,
    rclr: Clr,
    /// An `a:noFill` settles it: a colour that comes later does not fill
    fill_kimatta: bool,
    line_kimatta: bool,
    /// The open element of `xdr:from` / `xdr:to`
    cur: Vec<u8>,
    /// The paragraphs and runs of the text as the file says them (see `shaperuns`)
    rp_paras: Vec<super::super::shaperuns::RawPara>,
    rp_para: Option<super::super::shaperuns::RawPara>,
    rp_run: Option<super::super::shaperuns::RawRun>,
    /// The format before the first run: what the shape's style gave
    rp_base: Option<book::TextFmt>,
    text_locked: bool,
    /// Where the open `a:fld` starts in the drawing
    fld_start: Option<usize>,
}

impl DrawingReader {
    pub fn new() -> Self {
        DrawingReader { path_w: 1000.0, path_h: 1000.0, line_w: 1.5, ..Default::default() }
    }

    /// An element begins
    pub fn start(&mut self, xml: &str, theme: &[String], r: &mut Reader<&[u8]>, e: BytesStart<'_>, start_pos: usize) {
        match local(e.name().as_ref()) {
            // **数式(OMML)。** 部分木ごと読み飛ばし、LaTeX に直して
            // 控えます。飛ばさないと中の `m:t` が図形の文字に混ざります
            // (docx で同じ穴を踏みました)。`a14:m` は接頭辞を落とすと `m`
            b"m" | b"oMath" | b"oMathPara" if self.in_body => {
                let name = e.name().to_owned();
                if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                    self.last_pos = r.buffer_position() as usize;
                    if self.math.is_none() {
                        self.math = typeset::omml::to_latex(&xml[start_pos..self.last_pos]);
                    }
                    self.fallback_wo_tobasu = true;
                }
            }
            // 数式の代わりの字(`mc:Fallback`)。数式を採ったときだけ
            // 落とします — 他の `mc:Fallback` の中身は要ります
            b"Fallback" if self.fallback_wo_tobasu => {
                let name = e.name().to_owned();
                if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                    self.last_pos = r.buffer_position() as usize;
                }
                self.fallback_wo_tobasu = false;
            }
            t @ (b"oneCellAnchor" | b"twoCellAnchor" | b"absoluteAnchor") => self.anchor(&e, t, start_pos),
            b"from" => self.in_from = true,
            b"to" => self.in_to = true,
            t @ (b"col" | b"row" | b"colOff" | b"rowOff") if self.in_from || self.in_to => {
                self.cur = t.to_vec()
            }
            // コネクタ(cxnSp)も図形と同じ持ち物(spPr に prstGeom)。
            // 同じ道で読む — 酒税の様式の直線はこれで入っている
            b"sp" | b"cxnSp" => {
                self.in_sp = true;
                self.tfmt.color = None;
                (self.in_style, self.style_ref, self.style_none) = (false, 0, false);
                (self.in_rpr, self.run_clr) = (false, false);
            }
            b"style" if self.in_sp => self.in_style = true,
            b"lnRef" | b"fillRef" | b"effectRef" | b"fontRef" if self.in_style => {
                self.style_ref = match local(e.name().as_ref()) {
                    b"lnRef" => 1,
                    b"fillRef" => 2,
                    b"effectRef" => 3,
                    _ => 4,
                };
                // idx 0 means no line / no fill (ECMA-376 20.1.4.2.19 fillRef, 20.1.4.2.19 lnRef)
                self.style_none = self.style_ref <= 2 && attr(&e, "idx").as_deref() == Some("0");
            }
            // A colour of the style: the font reference gives the text colour; the line
            // and fill references give a line or fill only where the shape's own `spPr`
            // said nothing. The effect reference gives none.
            b"srgbClr" | b"sysClr" | b"schemeClr" if self.in_style => match self.style_ref {
                4 if self.tfmt.color.is_none() => self.tfmt.color = dml_base(&e, theme),
                1 | 2 if !self.style_none => {
                    let for_line = self.style_ref == 1;
                    let unset = if for_line { self.line.is_none() && !self.line_kimatta } else { self.fill.is_none() && !self.fill_kimatta };
                    if unset {
                        self.clr = dml_base(&e, theme).map(|b| (b, for_line, Vec::new()));
                    }
                }
                _ => {}
            },
            // The colour of a run (`a:rPr/a:solidFill`) wins over the style's font colour
            b"srgbClr" | b"sysClr" | b"schemeClr" if self.in_rpr && (!self.run_clr || self.rp_run.is_some()) && !self.in_effect => {
                self.rclr = dml_base(&e, theme).map(|b| (b, self.in_ln, Vec::new()));
            }
            // **束(grpSp)。** 名前 `jogrp{番号}` が束の番号です。
            // 中の図形は1つの入れ物に並ぶので、子ごとに押し出します
            // (2026-08-29 発注者「グループ化」)
            // **`grpSp` 自身は名前を持ちません。** 番号は中の
            // `nvGrpSpPr/cNvPr` の名前(`jogrp{番号}`)にあります。
            // ここで目印だけ立て、番号は次の `cNvPr` で拾います
            // (2026-08-29。開始タグから拾おうとして 0 のままでした)
            b"grpSp" => self.in_grp = Some(0),
            b"cNvPr" if self.in_grp == Some(0) => {
                self.in_grp = Some(
                    attr(&e, "name")
                        .as_deref()
                        .and_then(|n| n.strip_prefix("jogrp"))
                        .and_then(|n| n.parse::<u32>().ok())
                        .unwrap_or(0),
                );
            }
            // グラフの入れ物。**中に入らない** — 在ったことだけ控える
            b"graphicFrame" => self.is_chart = true,
            // The chart part of the frame (`c:chart r:id`, 20.5.2.17 / 21.2.2.27)
            b"chart" if self.is_chart => self.chart_rid = attr(&e, "id"),
            // A slicer or a timeline. The shape an old Excel shows in its place says that it cannot
            // be used there: it is not drawn
            b"graphicData" if attr(&e, "uri").is_some_and(|u| u.ends_with("/slicer") || u.ends_with("/timeslicer")) => {
                self.is_slicer = true;
                self.fallback_wo_tobasu = true;
            }
            // The frame holds a diagram, not a chart
            b"graphicData" if attr(&e, "uri").as_deref() == Some(DIAGRAM_URI) => {
                self.is_smart = true;
            }
            b"relIds" if self.is_smart => self.smart_dm = attr(&e, "dm"),
            b"cNvPr" if self.sp_name.is_none() => self.sp_name = attr(&e, "name"),
            b"off" if self.in_sp && self.in_grp.is_some() => {
                self.ko_off = (
                    attr(&e, "x").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                    attr(&e, "y").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                );
            }
            b"pic" => self.in_pic = self.embed.is_none(),
            b"srcRect" => self.cut(&e),
            b"clientData" => self.client(&e),
            b"xfrm" if self.in_sp || self.in_pic => {
                self.rot = attr(&e, "rot")
                    .and_then(|v| v.parse::<i64>().ok())
                    .map(|v| v as f32 / 60000.0)
                    .unwrap_or(0.0);
                self.flip_h = attr(&e, "flipH").as_deref() == Some("1");
                self.flip_v = attr(&e, "flipV").as_deref() == Some("1");
            }
            b"effectLst" => self.in_effect = true,
            b"txBody" => self.in_body = true,
            // **塗らない・線を引かないの指定。** 見たらそこで決まり
            b"noFill" if self.in_sp && !self.in_effect && !self.in_body => {
                if self.in_ln {
                    self.line_kimatta = true;
                } else {
                    self.fill_kimatta = true;
                }
            }
            b"outerShdw" if self.in_sp => self.shadow = true,
            b"ln" => {
                self.in_ln = true;
                // the outline of a run (`a:rPr/a:ln`) is not the line of the shape
                if let (Some(w), false) = (attr(&e, "w").and_then(|v| v.parse::<f32>().ok()), self.in_rpr) {
                    self.line_w = w / 12700.0;
                }
            }
            b"p" if self.in_body => self.rp_para = Some(Default::default()),
            b"r" | b"fld" | b"br" if self.in_body => {
                self.rp_base.get_or_insert_with(|| self.tfmt.clone());
                let mut run: super::super::shaperuns::RawRun = Default::default();
                match local(e.name().as_ref()) {
                    // A field is kept as the file wrote it (see `book::ParaField`)
                    b"fld" => self.fld_start = Some(start_pos),
                    b"br" => run.text.push(book::LINE_BREAK),
                    _ => {}
                }
                self.rp_run = Some(run);
            }
            b"bodyPr" | b"pPr" | b"buChar" | b"buAutoNum" | b"buNone" | b"rPr" | b"defRPr"
                if self.in_sp =>
            self.text_props(&e),
            b"blip" => {
                if self.embed.is_none() {
                    self.embed = attr(&e, "embed");
                }
            }
            b"prstGeom" => {
                if self.prst.is_none() {
                    self.prst = attr(&e, "prst");
                }
            }
            b"custGeom" => {
                self.has_custom = true;
                self.custom_at = r.buffer_position() as usize;
            }
            // A colour with children (alpha, shade, tint, …) comes as Start:
            // keep its base and gather the transforms until its End
            b"srgbClr" | b"sysClr" | b"schemeClr" if self.in_sp && !self.in_effect && !self.in_body => {
                let unset = if self.in_ln { self.line.is_none() && !self.line_kimatta } else { self.fill.is_none() && !self.fill_kimatta };
                if unset {
                    self.clr = dml_base(&e, theme).map(|b| (b, self.in_ln, Vec::new()));
                }
            }
            b"path" if self.has_custom => {
                // w / h missing or 0: the path uses the shape's own extent
                let (ew, eh) = self.sp_ext.unwrap_or((1000.0, 1000.0));
                let pick = |k: &str, own: f32| {
                    attr(&e, k).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0).unwrap_or(own)
                };
                self.path_w = pick("w", ew);
                self.path_h = pick("h", eh);
            }
            b"t" if self.in_sp => self.in_t = true,
            // **Start と Empty の両方で来る。** bodyPr も pPr も rPr も
            // 中に何か持てば Start、持たなければ Empty — 片方だけ見ていると
            // 「箇条書きを付けた途端に揃えが読めなくなる」ような穴になる
            // (sheet_view で一度踏んだのと同じ道理)
            b"bodyPr" | b"pPr" | b"buChar" | b"buAutoNum" | b"buNone" | b"rPr"
                if self.in_sp =>
            {
                text_fmt_attr(&e, &mut self.tfmt);
            }
            // **小道の区間。中に <a:pt/> を持つので Start で来る**
            // (Empty 側に置いて一度取り逃がした — bodyPr で踏んだのと
            // 同じ道理。3つ組かどうかはここで決まる)
            b"cubicBezTo" if self.has_custom => {
                self.in_bez = true;
                self.bez.clear();
            }
            b"lnTo" if self.has_custom => self.in_bez = false,
            // 2本目以降の moveTo は**輪郭の切れ目**(穴など)
            b"moveTo" if self.has_custom => {
                self.in_bez = false;
                self.next_starts = true;
            }
            _ => self.cur.clear(),
        }
    }

    /// An element without content
    pub fn empty(&mut self, theme: &[String], e: BytesStart<'_>) {
        match local(e.name().as_ref()) {
            // No fill and no line said by the shape itself: the references of its style give none
            b"noFill" if self.in_sp && !self.in_effect && !self.in_body && !self.in_style => {
                if self.in_ln {
                    self.line_kimatta = true;
                } else {
                    self.fill_kimatta = true;
                }
            }
            b"graphicData" if attr(&e, "uri").as_deref() == Some(DIAGRAM_URI) => {
                self.is_smart = true;
            }
            b"relIds" if self.is_smart => self.smart_dm = attr(&e, "dm"),
            b"chart" if self.is_chart => self.chart_rid = attr(&e, "id"),
            b"pos" if self.is_abs && !self.in_sp && self.col.is_none() => {
                self.col = Some(0);
                self.row = Some(0);
                self.off_x = attr(&e, "x").and_then(|v| v.parse().ok()).unwrap_or(0);
                self.off_y = attr(&e, "y").and_then(|v| v.parse().ok()).unwrap_or(0);
            }
            b"ext" => {
                if self.cx.is_none() {
                    self.cx = attr(&e, "cx").and_then(|v| v.parse().ok());
                    self.cy = attr(&e, "cy").and_then(|v| v.parse().ok());
                }
                if self.in_sp || self.in_pic {
                    if let Some((w, h)) = attr(&e, "cx").zip(attr(&e, "cy")) {
                        if let (Ok(w), Ok(h)) = (w.parse::<f32>(), h.parse::<f32>()) {
                            self.sp_ext = Some((w, h));
                        }
                    }
                }
            }
            b"blip" => {
                if self.embed.is_none() {
                    self.embed = attr(&e, "embed");
                }
            }
            // **束の番号は自己完結のタグで来ます**(`<xdr:cNvPr …/>`)。
            // 開始タグの腕だけに書いて、番号が 0 のままでした(2026-08-29)
            b"cNvPr" if self.in_grp == Some(0) => {
                self.in_grp = Some(
                    attr(&e, "name")
                        .as_deref()
                        .and_then(|n| n.strip_prefix("jogrp"))
                        .and_then(|n| n.parse::<u32>().ok())
                        .unwrap_or(0),
                );
            }
            b"cNvPr" if self.sp_name.is_none() => self.sp_name = attr(&e, "name"),
            // 束の子の、束の中での位置(EMU)
            b"off" if self.in_sp && self.in_grp.is_some() => {
                self.ko_off = (
                    attr(&e, "x").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                    attr(&e, "y").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                );
            }
            // 調整値(avLst の gd)。custGeom の gdLst と混同しない
            // よう、prstGeom を見た後だけ拾う。式は必ず "val N"
            b"gd" if self.prst.is_some() && !self.has_custom => {
                if let (Some(n), Some(f)) = (attr(&e, "name"), attr(&e, "fmla")) {
                    if let Some(v) = f.strip_prefix("val ").and_then(|v| v.trim().parse::<f32>().ok()) {
                        self.adj_list.push((n, v));
                    }
                }
            }
            b"pt" if self.has_custom => self.point(&e),
            // A colour with no children: its base is the colour
            // (a:schemeClr refers to the theme, ECMA-376 20.1.2.3.29)
            b"srgbClr" | b"sysClr" | b"schemeClr" if self.in_style => match self.style_ref {
                4 if self.tfmt.color.is_none() => self.tfmt.color = dml_base(&e, theme),
                1 if !self.style_none && self.line.is_none() && !self.line_kimatta => self.line = dml_base(&e, theme),
                2 if !self.style_none && self.fill.is_none() && !self.fill_kimatta => self.fill = dml_base(&e, theme),
                _ => {}
            },
            b"srgbClr" | b"sysClr" | b"schemeClr" if self.in_rpr && (!self.run_clr || self.rp_run.is_some()) && !self.in_effect => {
                if let Some(c) = dml_base(&e, theme) {
                    if self.in_ln { self.rpr_ln_clr.get_or_insert(c); } else { self.rpr_fill.get_or_insert(c); }
                }
            }
            b"srgbClr" | b"sysClr" | b"schemeClr" if self.in_sp && !self.in_effect && !self.in_body => {
                let v = dml_base(&e, theme);
                if self.in_ln {
                    if self.line.is_none() && !self.line_kimatta {
                        self.line = v;
                    }
                } else if self.fill.is_none() && !self.fill_kimatta {
                    self.fill = v;
                }
            }
            // Colour transforms inside the colour being read
            // (ECMA-376 20.1.2.3: shade, tint, lumMod, lumOff)
            t @ (b"shade" | b"tint" | b"lumMod" | b"lumOff" | b"satMod") if self.rclr.is_some() => {
                if let (Some(v), Some((_, _, mods))) =
                    (attr(&e, "val").and_then(|v| v.parse::<f32>().ok()), self.rclr.as_mut())
                {
                    mods.push((String::from_utf8_lossy(t).into_owned(), v / 100_000.0));
                }
            }
            t @ (b"shade" | b"tint" | b"lumMod" | b"lumOff" | b"satMod") if self.clr.is_some() => {
                if let (Some(v), Some((_, _, mods))) =
                    (attr(&e, "val").and_then(|v| v.parse::<f32>().ok()), self.clr.as_mut())
                {
                    mods.push((String::from_utf8_lossy(t).into_owned(), v / 100_000.0));
                }
            }
            // The line's preset dash (ECMA-376 20.1.8.48)
            b"prstDash" if self.in_sp && self.in_ln => {
                self.dash = attr(&e, "val").filter(|v| v != "solid");
            }
            // Its ends (ECMA-376 20.1.8.38, 20.1.8.57)
            t @ (b"headEnd" | b"tailEnd") if self.in_sp && self.in_ln => {
                let end = attr(&e, "type").and_then(|k| book::ends::LineEnd::of(&k, attr(&e, "w").as_deref(), attr(&e, "len").as_deref()));
                self.ends[usize::from(t == b"tailEnd")] = end;
            }
            // A line break inside a paragraph (ECMA-376 21.1.2.2.1)
            b"br" if self.in_body => {
                self.text.push(book::LINE_BREAK);
                if let Some(p) = self.rp_para.as_mut() {
                    self.rp_base.get_or_insert_with(|| self.tfmt.clone());
                    p.runs.push(super::super::shaperuns::RawRun { text: book::LINE_BREAK.to_string(), ..Default::default() });
                }
            }
            // The run's font (ECMA-376 21.1.2.3.3 ea, 21.1.2.3.7 latin).
            // The model has one font per box: the first ea, or else the
            // first latin. `+mn-ea` and the like point at the theme's
            // fonts and are left out
            t @ (b"ea" | b"latin") if self.in_body => {
                if let Some(face) = attr(&e, "typeface").filter(|f| !f.is_empty() && !f.starts_with('+')) {
                    let ea = t == b"ea";
                    if let Some(r) = self.rp_run.as_mut().filter(|r| r.font.is_none() || (ea && !r.font_ea)) {
                        r.font = Some(face.clone());
                        r.font_ea = ea;
                    }
                    if self.tfmt.font.is_none() || (ea && !self.font_from_ea) {
                        self.tfmt.font = Some(face);
                        self.font_from_ea = ea;
                    }
                }
            }
            b"alpha" if self.in_sp && !self.in_effect && self.alpha.is_none() => {
                self.alpha = attr(&e, "val")
                    .and_then(|v| v.parse::<f32>().ok())
                    .map(|v| v / 100_000.0);
            }
            b"outerShdw" if self.in_sp => self.shadow = true,
            // テキストボックスの組み方。**Start と Empty の両方で来る** —
            // bodyPr も pPr も rPr も、中に何か持てば Start、持たなければ
            // Empty。片方だけ見ていると「箇条書きを付けた途端に揃えが
            // 読めなくなる」種類の穴になる(sheet_view で一度踏んだ道理)
            b"bodyPr" | b"pPr" | b"buChar" | b"buAutoNum" | b"buNone" | b"rPr"
                if self.in_sp =>
            {
                if let Some(p) = self.rp_para.as_mut().filter(|_| self.in_body) {
                    super::super::shaperuns::para_attr(&e, p);
                }
                if local(e.name().as_ref()) == b"rPr" {
                    if let Some(r) = self.rp_run.as_mut() {
                        super::super::shaperuns::run_attr(&e, r);
                    }
                }
                text_fmt_attr(&e, &mut self.tfmt);
            }
            b"ln" if self.in_sp => {
                if let Some(w) = attr(&e, "w").and_then(|v| v.parse::<f32>().ok()) {
                    self.line_w = w / 12700.0;
                }
            }
            b"off" if self.in_sp && self.in_grp.is_some() => {
                self.ko_off = (
                    attr(&e, "x").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                    attr(&e, "y").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                );
            }
            b"pic" => self.in_pic = self.embed.is_none(),
            b"srcRect" => self.cut(&e),
            b"clientData" => self.client(&e),
            b"xfrm" if self.in_sp || self.in_pic => {
                self.rot = attr(&e, "rot")
                    .and_then(|v| v.parse::<i64>().ok())
                    .map(|v| v as f32 / 60000.0)
                    .unwrap_or(0.0);
                self.flip_h = attr(&e, "flipH").as_deref() == Some("1");
                self.flip_v = attr(&e, "flipV").as_deref() == Some("1");
            }
            _ => {}
        }
    }

    /// An element ends
    pub fn end(&mut self, xml: &str, r: &mut Reader<&[u8]>, e: BytesEnd<'_>) {
        match local(e.name().as_ref()) {
            b"from" => {
                self.in_from = false;
                self.cur.clear();
            }
            b"to" => {
                self.in_to = false;
                self.cur.clear();
            }
            b"col" | b"row" | b"colOff" | b"rowOff" => self.cur.clear(),
            b"ln" => self.in_ln = false,
            b"srgbClr" | b"sysClr" | b"schemeClr" if self.clr.is_some() => {
                if let Some((base, for_line, mods)) = self.clr.take() {
                    let m: Vec<(&str, f32)> = mods.iter().map(|(n, v)| (n.as_str(), *v)).collect();
                    let c = Some(book::theme::dml_color(&base, &m));
                    if for_line { self.line = c } else { self.fill = c }
                }
            }
            b"txBody" => self.in_body = false,
            b"style" => (self.in_style, self.style_ref, self.style_none) = (false, 0, false),
            b"lnRef" | b"fillRef" | b"effectRef" | b"fontRef" => (self.style_ref, self.style_none) = (0, false),
            b"srgbClr" | b"sysClr" | b"schemeClr" if self.rclr.is_some() => {
                if let Some((base, for_ln, mods)) = self.rclr.take() {
                    let m: Vec<(&str, f32)> = mods.iter().map(|(n, v)| (n.as_str(), *v)).collect();
                    let c = book::theme::dml_color(&base, &m);
                    if for_ln { self.rpr_ln_clr.get_or_insert(c); } else { self.rpr_fill.get_or_insert(c); }
                }
            }
            b"rPr" | b"defRPr" => {
                if let Some(r) = self.rp_run.as_mut().filter(|_| local(e.name().as_ref()) == b"rPr") {
                    r.color = self.rpr_ln_clr.clone().or_else(|| self.rpr_fill.clone());
                }
                // Text art is drawn as plain letters: a solid outline (`a:ln`) gives the
                // letter colour, since it is what makes the letters readable; else the fill
                if let (false, Some(c)) = (self.run_clr, self.rpr_ln_clr.take().or_else(|| self.rpr_fill.take())) {
                    self.tfmt.color = Some(c);
                    self.run_clr = true;
                }
                (self.in_rpr, self.rpr_fill, self.rpr_ln_clr, self.rclr) = (false, None, None, None);
            }
            // Each paragraph starts a new line (ECMA-376 21.1.2.2.6); an
            // empty paragraph keeps its line
            b"r" | b"fld" | b"br" if self.in_body => {
                if let (Some(mut run), Some(p)) = (self.rp_run.take(), self.rp_para.as_mut()) {
                    match local(e.name().as_ref()) {
                        b"fld" => run.field = self.fld_start.take().map(|a| xml[a..r.buffer_position() as usize].to_string()),
                        b"br" => self.text.push(book::LINE_BREAK),
                        _ => {}
                    }
                    p.runs.push(run);
                }
            }
            b"p" if self.in_body => {
                self.text.push('\n');
                if let Some(p) = self.rp_para.take() {
                    self.rp_paras.push(p);
                }
            }
            b"custGeom" => self.custom_end(xml, r.buffer_position() as usize),
            b"effectLst" => self.in_effect = false,
            b"t" => self.in_t = false,
            // **束の子は、その場で1つ押し出します。** 入れ物の終わりまで
            // 待つと、最後の子だけになります(2026-08-29)
            b"sp" | b"cxnSp" if self.in_grp.is_some() => self.child_end(),
            b"oneCellAnchor" | b"twoCellAnchor" | b"absoluteAnchor" => self.anchor_end(),
            _ => {}
        }
    }

    /// Text between elements
    pub fn text(&mut self, t: BytesText<'_>) {
        if self.in_t {
            if let Some(r) = self.rp_run.as_mut() {
                r.text.push_str(&t.unescape().unwrap_or_default());
            }
            self.text.push_str(&t.unescape().unwrap_or_default());
        } else if !self.cur.is_empty() {
            let raw = t.unescape().unwrap_or_default();
            let v: i64 = raw.trim().parse().unwrap_or(0);
            match (self.cur.as_slice(), self.in_to) {
                (b"col", false) => self.col = Some(v.max(0) as u32),
                (b"row", false) => self.row = Some(v.max(0) as u32),
                (b"colOff", false) => self.off_x = v,
                (_, false) => self.off_y = v,
                (b"col", true) => self.to_col = Some(v.max(0) as u32),
                (b"row", true) => self.to_row = Some(v.max(0) as u32),
                (b"colOff", true) => self.to_off_x = v,
                (_, true) => self.to_off_y = v,
            }
        }
    }

    /// An anchor begins: nothing of the one before it stays
    fn anchor(&mut self, e: &BytesStart<'_>, t: &[u8], start_pos: usize) {
        self.anchor_start = start_pos;
        (self.col, self.row, self.cx, self.cy, self.embed, self.prst, self.fill, self.line) =
            (None, None, None, None, None, None, None, None);
        (self.off_x, self.off_y) = (0, 0);
        (self.to_col, self.to_row) = (None, None);
        (self.to_off_x, self.to_off_y) = (0, 0);
        self.adj_list.clear();
        self.is_two = t == b"twoCellAnchor";
        self.is_abs = t == b"absoluteAnchor";
        self.to_cells = t == b"twoCellAnchor"
            && !matches!(
                attr(e, "editAs").as_deref(),
                Some("oneCell") | Some("absolute")
            );
        self.text.clear();
        (self.rp_paras, self.rp_para, self.rp_run, self.rp_base, self.text_locked) = (Vec::new(), None, None, None, false);
        // **組み方も1つずつ畳む。** 畳まないと、前の図形の
        // 揃えや箇条書きが次の箱に漏れる — 1つだけの試験では
        // 出ず、6つ並べた実物の見本で初めて出た(2026-08-13)
        self.tfmt = book::TextFmt::default();
        self.pts.clear();
        self.sp_name = None;
        self.has_custom = false;
        self.free = None;
        (self.path_w, self.path_h) = (1000.0, 1000.0);
        self.sp_ext = None;
        self.in_pic = false;
        self.crop = [0.0; 4];
        self.no_print = false;
        self.in_sp = false;
        self.in_grp = None;
        self.ko_off = (0, 0);
        self.in_ln = false;
        self.is_chart = false;
        self.is_smart = false;
        self.is_slicer = false;
        self.smart_dm = None;
        self.rot = 0.0;
        (self.flip_h, self.flip_v) = (false, false);
        self.line_w = 1.5;
        self.alpha = None;
        self.shadow = false;
        self.in_effect = false;
        self.in_body = false;
        (self.in_style, self.style_ref, self.style_none) = (false, 0, false);
        (self.in_rpr, self.run_clr) = (false, false);
        self.fill_kimatta = false;
        self.line_kimatta = false;
        self.dash = None;
        self.ends = [None, None];
        self.clr = None;
        self.font_from_ea = false;
    }

    /// The properties of the text, of a paragraph or of a run
    fn text_props(&mut self, e: &BytesStart<'_>) {
        if let Some(p) = self.rp_para.as_mut().filter(|_| self.in_body) {
            super::super::shaperuns::para_attr(e, p);
        }
        if local(e.name().as_ref()) == b"rPr" {
            if let Some(r) = self.rp_run.as_mut() {
                super::super::shaperuns::run_attr(e, r);
            }
        }
        text_fmt_attr(e, &mut self.tfmt);
        self.in_rpr = matches!(local(e.name().as_ref()), b"rPr" | b"defRPr");
        (self.rpr_fill, self.rpr_ln_clr, self.rclr) = (None, None, None);
    }

    /// A point of an `a:custGeom`
    fn point(&mut self, e: &BytesStart<'_>) {
        let x = attr(e, "x").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        let y = attr(e, "y").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        let at = (x / self.path_w.max(1.0), y / self.path_h.max(1.0));
        // **曲線の中では3つ組**(制御点2つ → 着地点)。
        // 制御点は前の点の c_out / この点の c_in へ振り分ける
        if self.in_bez {
            self.bez.push(at);
            if self.bez.len() == 3 {
                if let Some(prev) = self.pts.last_mut() {
                    prev.c_out = Some(self.bez[0]);
                }
                self.pts.push(book::PathPoint {
                    at: self.bez[2],
                    start: false,
                    c_in: Some(self.bez[1]),
                    c_out: None,
                });
                self.bez.clear();
            }
        } else if std::mem::take(&mut self.next_starts) && !self.pts.is_empty() {
            self.pts.push(book::PathPoint::start_at(at.0, at.1));
        } else {
            self.pts.push(book::PathPoint::at(at.0, at.1));
        }
    }

    /// The end of an `a:custGeom`: a free form, unless this program wrote it as a line
    fn custom_end(&mut self, xml: &str, to: usize) {
        let (w, h) = self.sp_ext.unwrap_or((1000.0, 1000.0));
        let form = &xml[self.custom_at..to];
        let points = book::freeform::points_of(&format!(r#"<a:ext cx="{w}" cy="{h}"/>{form}"#));
        // Ink and sparklines saved by this program are lines on a grid of 10000
        let own = self.sp_name.as_deref().is_some_and(|n| n.starts_with("jo:"))
            || form.matches("<a:path ").count() == form.matches(OWN_LINE).count();
        if !points.is_empty() && !own {
            // (a path says for itself that it is not filled: ECMA-376 20.1.9.15)
            let filled = form.split("<a:path ").skip(1).any(|p| !p.split('>').next().unwrap_or("").contains("fill=\"none\""));
            self.free = Some((points, filled));
        }
    }

    /// The end of a shape of a group. It is put out at once: waiting for the end of the anchor
    /// would leave only the last one
    fn child_end(&mut self) {
        self.in_sp = false;
        let g = self.in_grp.unwrap_or(0);
        let btext = box_text(&self.text);
        let paras = finish_runs(&mut self.tfmt, self.rp_base.take(), std::mem::take(&mut self.rp_paras), btext.as_deref());
        let tpl = book::SheetShape {
            fill: self.fill.take(),
            line: self.line.take(),
            text: btext,
            paras,
            text_locked: std::mem::take(&mut self.text_locked),
            text_fmt: self.tfmt.clone(),
            name: self.sp_name.clone(),
            rot: self.rot,
            flip_h: self.flip_h,
            flip_v: self.flip_v,
            line_w: self.line_w,
            dash: self.dash.clone(),
            ends: self.ends,
            alpha: self.alpha.unwrap_or(1.0),
            shadow: self.shadow,
            group: g,
            adj: std::mem::take(&mut self.adj_list),
            ..Default::default()
        };
        let shape = match (self.prst.take(), self.free.take()) {
            (Some(kind), _) => Some(book::SheetShape { kind, ..tpl }),
            (None, Some(f)) => Some(free_shape(f, tpl)),
            (None, None) => None,
        };
        if let (Some(c), Some(rr), Some(shape)) = (self.col, self.row, shape) {
            self.grp_out.push((
                Pos::new(rr, c),
                self.off_x + self.ko_off.0,
                self.off_y + self.ko_off.1,
                self.cx.unwrap_or(300 * 9525),
                self.cy.unwrap_or(200 * 9525),
                DrawKind::Shape(Box::new(shape)),
            ));
        }
        // 次の子のために、1つぶんだけ畳みます
        self.pts.clear();
        self.has_custom = false;
        self.sp_ext = None;
        (self.fill_kimatta, self.line_kimatta) = (false, false);
        (self.fill, self.line) = (None, None);
        self.dash = None;
        self.ends = [None, None];
        self.font_from_ea = false;
        self.text.clear();
        self.tfmt = book::TextFmt::default();
        self.ko_off = (0, 0);
        self.rot = 0.0;
        (self.flip_h, self.flip_v) = (false, false);
        self.line_w = 1.5;
        self.alpha = None;
        self.shadow = false;
    }

    /// `a:srcRect`: what is cut off each side of a picture, in 1/1000 of a percent
    fn cut(&mut self, e: &BytesStart) {
        if self.in_pic {
            self.crop = ["l", "t", "r", "b"].map(|k| attr(e, k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 100_000.0);
        }
    }

    fn client(&mut self, e: &BytesStart) {
        self.no_print = matches!(attr(e, "fPrintsWithSheet").as_deref(), Some("0" | "false"));
    }

    /// The end of an anchor: the picture, shape, chart, diagram or formula it holds
    fn anchor_end(&mut self) {
        if self.in_grp.is_some() {
            for (.., k) in &mut self.grp_out {
                if let DrawKind::Shape(s) = k {
                    s.no_print = self.no_print;
                }
            }
            self.out.append(&mut self.grp_out);
            self.in_grp = None;
            return;
        }
        // Template for the shape (position and size are filled in
        // by the receiver)
        let btext = box_text(&self.text);
        let paras = finish_runs(&mut self.tfmt, self.rp_base.take(), std::mem::take(&mut self.rp_paras), btext.as_deref());
        let tpl = book::SheetShape {
            fill: self.fill.take(),
            line: self.line.take(),
            text: btext,
            paras,
            text_locked: std::mem::take(&mut self.text_locked),
            text_fmt: self.tfmt.clone(),
            name: self.sp_name.clone(),
            no_print: self.no_print,
            rot: self.rot,
            flip_h: self.flip_h,
            flip_v: self.flip_v,
            line_w: self.line_w,
            dash: self.dash.clone(),
            ends: self.ends,
            alpha: self.alpha.unwrap_or(1.0),
            shadow: self.shadow,
            adj: std::mem::take(&mut self.adj_list),
            to: match (self.to_cells, self.to_col, self.to_row) {
                (true, Some(c), Some(r)) => Some((
                    Pos::new(r, c),
                    self.to_off_x as f32 / 9525.0,
                    self.to_off_y as f32 / 9525.0,
                )),
                _ => None,
            },
            ..Default::default()
        };
        let kind = match (self.embed.take(), self.prst.take(), self.has_custom) {
            // **数式が先。** 入れ物のテキストボックスではなく、
            // 中の式を出します
            _ if self.math.is_some() => self.math.take().map(DrawKind::Math),
            (Some(em), _, _) => Some(DrawKind::Image(em, book::PictureLook {
                rot: self.rot,
                flip_h: self.flip_h,
                flip_v: self.flip_v,
                crop: self.crop,
                no_print: self.no_print,
            })),
            (None, Some(pr), _) => Some(DrawKind::Shape(Box::new(
                book::SheetShape { kind: pr, ..tpl },
            ))),
            (None, None, true) if self.free.is_some() => {
                self.free.take().map(|f| DrawKind::Shape(Box::new(free_shape(f, tpl))))
            }
            (None, None, true) if !self.pts.is_empty() => {
                Some(DrawKind::Shape(Box::new(self.own_line(tpl))))
            }
            _ if self.is_slicer => Some(DrawKind::Slicer),
            _ if self.is_smart => Some(DrawKind::SmartArt(self.smart_dm.take().unwrap_or_default())),
            _ if self.is_chart => Some(DrawKind::Chart(
                self.chart_rid.take().unwrap_or_default(),
                // A twoCellAnchor holds the frame by its two cells whatever
                // `editAs` says (20.5.2.33; `editAs` only says how the frame
                // follows later changes of the cells, 20.5.3.2). The frame's
                // own `a:ext` may be 0, as in files written by openpyxl
                match (self.is_two, self.to_col, self.to_row) {
                    (true, Some(c), Some(r)) => Some((
                        Pos::new(r, c),
                        self.to_off_x as f32 / 9525.0,
                        self.to_off_y as f32 / 9525.0,
                    )),
                    _ => None,
                },
            )),
            _ => None,
        };
        if let (Some(c), Some(rr), Some(k)) = (self.col, self.row, kind) {
            let (mut w, mut h) = (self.cx.unwrap_or(300 * 9525), self.cy.unwrap_or(200 * 9525));
            // (the size of a oneCellAnchor is that of the turned box too)
            let lies = k.lies();
            if let Some((ow, oh)) = self.sp_ext {
                if lies && (w > h) != (ow > oh) && ow != oh {
                    std::mem::swap(&mut w, &mut h);
                }
            }
            // The anchor of a shape that lies on its side holds its turned box, about
            // the same middle. The second cell is not kept: the size rules
            let (x, y, k) = match k {
                mut k if lies => {
                    if let DrawKind::Shape(s) = &mut k {
                        s.to = None;
                    }
                    (self.off_x + (h - w) / 2, self.off_y + (w - h) / 2, k)
                }
                k => (self.off_x, self.off_y, k),
            };
            self.out.push((Pos::new(rr, c), x, y, w, h, k));
        }
    }

    /// A sparkline or ink that this program wrote
    fn own_line(&mut self, tpl: book::SheetShape) -> book::SheetShape {
        // 自作の札(jo:spark-col:底)があれば棒に組み直す。
        // 棒は4点1組の閉じた小道 — 先頭2点の中点が中心、
        // 1点目の y が先端
        // 札は `jo:種類:底[:印]`。**印は後から足した欄**なので
        // 無い古い札も読める(split_once で2欄に割ってから、
        // 残りをさらに割る)
        let marker = self.sp_name
            .as_deref()
            .and_then(|n| n.strip_prefix("jo:"))
            .and_then(|n| n.split_once(':'))
            .filter(|(k, _)| *k == "spark-col" || *k == "spark-wl");
        let marks = self.sp_name
            .as_deref()
            .and_then(|n| n.strip_prefix("jo:"))
            .and_then(|n| n.splitn(3, ':').nth(2))
            .map(book::SparkMarks::parse)
            .unwrap_or_default();
        match marker {
            Some((k, b)) if self.pts.len() >= 4 => {
                // 底は2欄目まで(3欄目の印を巻き込まない)
                let base: f32 =
                    b.split(':').next().unwrap_or(b).parse().unwrap_or(1.0);
                let tops: Vec<book::PathPoint> = self.pts
                    .chunks(4)
                    .filter(|c| c.len() == 4)
                    .map(|c| {
                        book::PathPoint::at(
                            (c[0].at.0 + c[1].at.0) / 2.0,
                            c[0].at.1,
                        )
                    })
                    .collect();
                book::SheetShape {
                    kind: k.into(),
                    points: tops,
                    base,
                    spark_marks: marks,
                    ..tpl
                }
            }
            _ => book::SheetShape {
                kind: "spark".into(),
                points: std::mem::take(&mut self.pts),
                spark_marks: marks,
                ..tpl
            },
        }
    }
}
