//! The faces in the PDF: which are used, the part of each that is embedded, and its parts

use super::*;

/// The parts of a face: the face, the CID font, its descriptor, the file and the map to Unicode
pub(super) type FontIds = (Ref, Ref, Ref, Ref, Ref);

/// Only the faces some text is set in are embedded and listed. The first
/// face is there for characters the named face lacks, and a page whose
/// text all has its face never uses it (a resume carried a whole unused
/// Hiragino beside BIZ UD)
pub(super) fn in_use(pages: &[Leaf], faces: &[ttf_parser::Face]) -> Vec<bool> {
    let mut in_use = vec![false; faces.len()];
    for page in pages {
        for p in &page.pieces {
            in_use[face_for(&p.text, p.font, faces)] = true;
        }
        if page.watermark.is_some() {
            in_use[0] = true;
        }
    }
    if !in_use.contains(&true) {
        in_use[0] = true;
    }
    in_use
}

/// The number of each letter in the part of the face that is embedded, for every face
type Gids = Vec<BTreeMap<char, u16>>;

/// 番号を詰め直して、使った字形だけの書体にする(書体ごとに)
pub(super) fn subsets(fonts: &[&[u8]], used_all: &[BTreeMap<char, u16>], in_use: &[bool]) -> Result<(Gids, Vec<Vec<u8>>), String> {
    let mut new_gid_all: Gids = Vec::with_capacity(fonts.len());
    let mut subsets: Vec<Vec<u8>> = Vec::with_capacity(fonts.len());
    for (fi, used) in used_all.iter().enumerate() {
        if !in_use[fi] {
            subsets.push(Vec::new());
            new_gid_all.push(BTreeMap::new());
            continue;
        }
        let mut remap = subsetter::GlyphRemapper::new();
        remap.remap(0); // .notdef は必ず 0 番
        let mut new_gid: BTreeMap<char, u16> = BTreeMap::new();
        for (c, g) in used {
            new_gid.insert(*c, remap.remap(*g));
        }
        // (With no coordinates a variable face is taken at its default weight. `subset` refuses one
        // with CFF2 outlines, such as Cantarell, the face of the GNOME desktop: a document that
        // names it could not be printed at all until 2026-12-26)
        subsets.push(subsetter::subset_with_variations(fonts[fi], 0, &[], &remap).map_err(|e| e.to_string())?);
        new_gid_all.push(new_gid);
    }
    Ok((new_gid_all, subsets))
}

/// 書体。Type0(CID)— 字の対応は PDF の側が持ちます
///
/// **名前は元の書体の物にします。** 前は全部 `Subset` と名乗っていて、
/// 出来た PDF を見ても何の書体で組んだのか分かりませんでした
/// (2026-08-28、Noto と BIZ UD を見比べようとして気づきました)。
/// 頭の6文字は「一部だけ埋めた」印で、PDF の決まりです
pub(super) fn embed(pdf: &mut Pdf, face: &ttf_parser::Face, (font, cid, desc, file, to_uni): FontIds, new_gid: &BTreeMap<char, u16>, subset: &[u8]) {
    let ps_name = base_font_name(face);
    let ps = ps_name.as_bytes();
    pdf.type0_font(font)
        .base_font(Name(ps))
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(cid)
        .to_unicode(to_uni);

    // **字形の持ち方で名乗りが変わります。** 日本語の書体は CFF(OpenType)の
    // ことが多く、TrueType と名乗ると読む側が「型と中身が食い違う」と言います
    // (2026-08-27 に pdftotext で見つけた)
    let is_cff = face.tables().cff.is_some();
    let upem = face.units_per_em() as f32;
    let mut cf = pdf.cid_font(cid);
    // **TrueType の字形だと名乗ります。** 名乗らないと読む側が
    // 「書体の型と中身が食い違う」と言います(2026-08-27 に見つけた)
    let kind = if is_cff {
        pdf_writer::types::CidFontType::Type0
    } else {
        pdf_writer::types::CidFontType::Type2
    };
    cf.subtype(kind)
        .base_font(Name(ps))
        .system_info(SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Identity"), supplement: 0 })
        .font_descriptor(desc)
        .cid_to_gid_map_predefined(Name(b"Identity"))
        .default_width(0.0);
    {
        // 字幅。**1000 を 1em とする PDF の単位**に直します
        let mut w = cf.widths();
        for (c, g) in new_gid.iter() {
            let adv = face
                .glyph_index(*c)
                .and_then(|i| face.glyph_hor_advance(i))
                .unwrap_or(0) as f32;
            w.same(*g, *g, adv / upem * 1000.0);
        }
        w.finish();
    }
    cf.finish();

    let bbox = face.global_bounding_box();
    let scale = |v: i16| v as f32 / upem * 1000.0;
    let mut fd = pdf.font_descriptor(desc);
    fd.name(Name(ps))
        .flags(FontFlags::SYMBOLIC)
        .bbox(Rect::new(scale(bbox.x_min), scale(bbox.y_min), scale(bbox.x_max), scale(bbox.y_max)))
        .italic_angle(0.0)
        .ascent(scale(face.ascender()))
        .descent(scale(face.descender()))
        .cap_height(face.capital_height().map(scale).unwrap_or(scale(face.ascender())))
        .stem_v(80.0);
    // **書体の埋め込みの許可(OS/2 の fsType)を守ります**(2026-09-09)。
    // 「埋め込み禁止」(Restricted)の書体は PDF に入れず、名前だけ書きます
    // (読む側が代わりの書体で出す)。Office の同梱書体を使うようになったので、
    // 権利者の指定を見てから埋める。ＭＳ 明朝・游・メイリオは「編集可能な
    // 埋め込み」(fsType=8)、Century は制限なし(0)で、どれも埋め込める
    let embeds = face
        .tables()
        .os2
        .and_then(|o| o.permissions())
        .map(|p| p != ttf_parser::Permissions::Restricted)
        .unwrap_or(true);
    // 埋める所も型で分かれます。CFF は FontFile3(OpenType)。
    // **同じ番号の物を2度書かない** — 1つの記述に足します
    if embeds {
        if is_cff {
            fd.font_file3(file);
        } else {
            fd.font_file2(file);
        }
    }
    fd.finish();
    if !embeds {
        return;
    }
    // **圧縮は自分で掛けます。** `filter` は「掛けた」と名乗るだけで、
    // 中身は触りません。名乗りだけ書いて圧縮しないと、読む側が
    // 「壊れた書体」と言います(2026-08-27 に pdftotext で見つけた)
    let packed = deflate(subset);
    let mut st = pdf.stream(file, &packed);
    st.filter(Filter::FlateDecode);
    if is_cff {
        // **CFF の実体は「何の形か」を流れの側で名乗ります。**
        // 名乗らないと読む側が「知らない書体の型」と言います
        st.pair(Name(b"Subtype"), Name(b"OpenType"));
    }
    st.finish();
}
