//! The parts that belong to one sheet: relationships, tables and comments

use super::*;

/// The people who wrote comments: one list for the workbook, `xl/persons/person.xml`
pub(super) fn persons(put: &mut Put<'_>, book: &Book) -> Result<Vec<String>, String> {
    // コメントを書いた人の一覧。**ブックに1つ**(xl/persons/person.xml)。
    // シートを回る前に集めておく — 同じ人が複数のシートに書いていても1件
    let book_persons: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        for s in &book.sheets {
            for th in s.comments.values() {
                for e in &th.entries {
                    if !v.contains(&e.who) {
                        v.push(e.who.clone());
                    }
                }
            }
        }
        v
    };
    if !book_persons.is_empty() {
        let list: String = book_persons
            .iter()
            .enumerate()
            .map(|(k, name)| {
                format!(
                    r#"<person displayName="{}" id="{}" userId="{}" providerId="None"/>"#,
                    esc(name),
                    guid(900_000 + k),
                    esc(name)
                )
            })
            .collect();
        put("xl/persons/person.xml", &format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<personList xmlns="{TCNS}" xmlns:x="{NS}">{list}</personList>"#))?;
    }
    Ok(book_persons)
}

/// The relationships of a sheet: the original's that stay, and those of the links, the comments, the
/// drawing and the tables. Also the legacy drawing that is left without its comment boxes
pub(super) fn rels(
    put: &mut Put<'_>,
    book: &Book,
    i: usize,
    orig: Option<&str>,
    pivot_rels: &str,
    plan: &LegacyPlan,
    drawing_no: usize,
) -> Result<(), String> {
    let sh = &book.sheets[i];
    // このシートの rels。原本のもの(図形など)は残し、
    // リンク・コメントのぶんはこちらが作り直す
    if !sh.links.is_empty() || !sh.comments.is_empty() || orig.is_some()
        || has_own_objects(sh)
        || !sh.tables.is_empty()
        || !pivot_rels.is_empty()
    {
        let mut inner = pivot_rels.to_string();
        if let Some(o) = &orig {
            for (id, ty, target, ext) in parse_rels(o) {
                if ty.ends_with("/hyperlink")
                    || ty.ends_with("/comments")
                    || ty.ends_with("/vmlDrawing")
                    || ty.ends_with("/table")
                    || ty.ends_with("/pivotTable")
                    // The thread parts are written again below, so the
                    // original's relationship to one would be a second
                    // one with the same Id, or to a part that is gone
                    || ty.ends_with("/threadedComment")
                {
                    continue;
                }
                inner.push_str(&format!(
                    r#"<Relationship Id="{}" Type="{}" Target="{}"{}/>"#,
                    esc(&id), esc(&ty), esc(&target),
                    if ext { r#" TargetMode="External""# } else { "" }
                ));
            }
        }
        for (n, (_, url)) in sh.links.iter().enumerate() {
            if url.starts_with('#') {
                continue; // 帳面の中の場所は location 属性だけで足りる
            }
            inner.push_str(&format!(
                r#"<Relationship Id="rIdHL{}" Type="{RNS}/hyperlink" Target="{}" TargetMode="External"/>"#,
                n + 1, esc(url)
            ));
        }
        let had_drawing = orig.is_some_and(|o| o.contains("/drawing\""));
        if has_own_objects(sh) && !had_drawing {
            inner.push_str(&format!(
                r#"<Relationship Id="rIdDRW" Type="{RNS}/drawing" Target="../drawings/drawingC{}.xml"/>"#,
                drawing_no
            ));
        }
        {
            let base: usize = book.sheets[..i].iter().map(|s| s.tables.len()).sum();
            for k in 0..sh.tables.len() {
                let n = base + k + 1;
                inner.push_str(&format!(
                    r#"<Relationship Id="rIdTBL{n}" Type="{RNS}/table" Target="../tables/table{n}.xml"/>"#
                ));
            }
        }
        // The original's legacy drawing (form controls, objects) and header and footer
        // pictures, under the ids the sheet's elements name
        if sh.comments.is_empty() {
            if let Some((rid, _)) = &plan.legacy {
                inner.push_str(&format!(
                    r#"<Relationship Id="{}" Type="{RNS}/vmlDrawing" Target="../drawings/vmlDrawing{}.vml"/>"#,
                    esc(rid), i + 1
                ));
            }
        }
        if let Some((rid, _)) = &plan.hf {
            inner.push_str(&format!(
                r#"<Relationship Id="{}" Type="{RNS}/vmlDrawing" Target="../drawings/vmlDrawingHF{}.vml"/>"#,
                esc(rid), i + 1
            ));
        }
        if !sh.comments.is_empty() {
            inner.push_str(&format!(
                r#"<Relationship Id="rIdCM" Type="{RNS}/comments" Target="../comments{}.xml"/>"#,
                i + 1
            ));
            inner.push_str(&format!(
                r#"<Relationship Id="rIdVML" Type="{RNS}/vmlDrawing" Target="../drawings/vmlDrawing{}.vml"/>"#,
                i + 1
            ));
            // スレッドの本体への道。**この関係が無いと Excel は
            // 古い写しだけを見る** = 返信も解決も無かったことになる
            inner.push_str(&format!(
                r#"<Relationship Id="rIdTC" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment{}.xml"/>"#,
                i + 1
            ));
        }
        put(&format!("xl/worksheets/_rels/sheet{}.xml.rels", i + 1), &format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{inner}</Relationships>"))?;
    }
    if plan.rest_only {
        if let Some((_, b)) = &plan.legacy {
            let rest = vml_without_notes(&String::from_utf8_lossy(b));
            let idmap = rest.idmap.join(",");
            put(&format!("xl/drawings/vmlDrawing{}.vml", i + 1), &format!(
                r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="{idmap}"/></o:shapelayout>{}{}</xml>"#,
                rest.shapetypes, rest.shapes))?;
        }
    }
    Ok(())
}

/// The table parts of a sheet
pub(super) fn tables(put: &mut Put<'_>, book: &Book, i: usize, sh: &Sheet, looks: &StylesOut) -> Result<(), String> {
    // 表オブジェクトの部品
    {
        let base: usize = book.sheets[..i].iter().map(|s| s.tables.len()).sum();
        for (k, t) in sh.tables.iter().enumerate() {
            let n = base + k + 1;
            let r = if t.a == t.b {
                t.a.a1()
            } else {
                format!("{}:{}", t.a.a1(), t.b.a1())
            };
            // 列の名前は見出し行から。空なら「列N」(Excel は空名を嫌う)
            let mut cols = String::new();
            let keep = sh.table_keep.get(&t.name);
            for (ci, c) in (t.a.col..=t.b.col).enumerate() {
                let nm = if t.header {
                    sh.get(Pos::new(t.a.row, c))
                        .map(|x| x.value.display())
                        .filter(|v| !v.is_empty())
                        .unwrap_or_else(|| format!("列{}", ci + 1))
                } else {
                    // No header cells: the names the file gave, which formulas refer to
                    t.col_names
                        .get(ci)
                        .filter(|v| !v.is_empty())
                        .cloned()
                        .unwrap_or_else(|| format!("列{}", ci + 1))
                };
                // What the total row holds for the column: its cell while the row is on,
                // what was kept while it is off (18.5.1.3)
                let total_text: Option<String> = if t.totals {
                    sh.get(Pos::new(t.b.row, c)).and_then(|x| match &x.formula {
                        Some(f) => Some(format!("={}", f.trim_start_matches('='))),
                        None => Some(x.value.display()).filter(|v| !v.is_empty()),
                    })
                } else {
                    t.total_keep.get(ci).cloned().flatten()
                };
                let (mut tattr, mut tbody) = total_column_xml(total_text.as_deref());
                // What the file said of the column and the model does not read: found by
                // name, so that a column that was renamed or moved does not take another's
                let written = nm.replace('\r', "_x000d_").replace('\n', "_x000a_").replace('\t', "_x0009_");
                if let Some((_, extra, kids)) = keep.and_then(|k| k.cols.iter().find(|c| c.0 == nm || c.0 == written)) {
                    for (a, v) in extra {
                        tattr.push_str(&format!(" {a}=\"{v}\""));
                    }
                    // The children of a column are in order: formula, total formula, xml mapping
                    tbody = format!("{kids}{tbody}");
                }
                // A line break, tab or carriage return in a header is written as Excel does
                // (`_x000a_`); a raw one in an attribute is read as a space and no longer
                // matches the header cell, and Excel refuses the file
                let nm = nm.replace('\r', "_x000d_").replace('\n', "_x000a_").replace('\t', "_x0009_");
                if tbody.is_empty() {
                    cols.push_str(&format!(r#"<tableColumn id="{}" name="{}"{tattr}/>"#, ci + 1, esc(&nm)));
                } else {
                    cols.push_str(&format!(r#"<tableColumn id="{}" name="{}"{tattr}>{tbody}</tableColumn>"#, ci + 1, esc(&nm)));
                }
            }
            let b01 = |v: bool| if v { "1" } else { "0" };
            // The table's own attributes and parts that the model does not read
            let (tab_attrs, sort_state, ext) = match keep {
                Some(k) => (
                    k.attrs.iter().map(|(a, v)| format!(" {a}=\"{v}\"")).collect::<String>(),
                    k.sort_state.clone(),
                    k.ext.clone(),
                ),
                None => Default::default(),
            };
            let xml = format!(
                concat!(
                    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                    r#"<table xmlns="{ns}" id="{n}" name="{nm}" displayName="{nm}" ref="{r}""#,
                    r#" headerRowCount="{hdr}" totalsRowCount="{tot}"{tab_attrs}>"#,
                    r#"{af}{sort_state}<tableColumns count="{cnt}">{cols}</tableColumns>"#,
                    r#"<tableStyleInfo{sty} showFirstColumn="{fc}""#,
                    r#" showLastColumn="{lc}" showRowStripes="{rs}" showColumnStripes="{cs}"/>"#,
                    r#"{ext}</table>"#
                ),
                ns = NS,
                n = n,
                nm = esc(&t.name),
                r = r,
                hdr = if t.header { 1 } else { 0 },
                tot = if t.totals { 1 } else { 0 },
                // A table without a header row has no filter buttons, so no autoFilter
                // either (18.5.1.2: the filter lies on the header row)
                af = if t.filter && t.header {
                    let af = match sh.table_filters.get(&t.name) {
                        Some(f) => auto_filter_xml(f, &looks.dxf_list, looks.dxf_off, keep.is_none_or(|k| k.sort_state.is_empty())),
                        None => format!(r#"<autoFilter ref="{r}"/>"#),
                    };
                    // The buttons a column hides come right after the opening tag
                    match keep.map(|k| k.filter_buttons.as_str()).filter(|b| !b.is_empty()) {
                        Some(b) => match af.strip_suffix("/>") {
                            Some(h) => format!("{h}>{b}</autoFilter>"),
                            None => match af.find('>') {
                                Some(i) => format!("{}{b}{}", &af[..=i], &af[i + 1..]),
                                None => af,
                            },
                        },
                        None => af,
                    }
                } else {
                    String::new()
                },
                cnt = (t.b.col - t.a.col + 1),
                cols = cols,
                tab_attrs = tab_attrs,
                sort_state = sort_state,
                ext = ext,
                // **原本の様式を据え置く。** ここを決め打ちにしていたので、
                // `TableStyleLight9` の帳票を開いて保存すると青くなっていた
                // No name for a table the file gave none (an empty name)
                sty = match t.style.as_deref() {
                    Some("") => String::new(),
                    s => format!(r#" name="{}""#, esc(s.unwrap_or("TableStyleMedium2"))),
                },
                fc = b01(t.first_col),
                lc = b01(t.last_col),
                rs = b01(t.banded_rows),
                cs = b01(t.banded_cols),
            );
            put(&format!("xl/tables/table{n}.xml"), &xml)?;
        }
    }
    Ok(())
}

/// The comments of a sheet, their boxes (VML) and the threaded comments
pub(super) fn comments(
    put: &mut Put<'_>,
    i: usize,
    sh: &Sheet,
    plan: &LegacyPlan,
    book_persons: &[String],
) -> Result<(), String> {
    // コメントの本体と、Excel がコメントに使う最小の VML 図形
    if !sh.comments.is_empty() {
        let persons = book_persons;
        // Every comment is the head of a thread: its legacy copy is by the author
        // `tc={id}` and carries `xr:uid` with the id of the thread's first entry, which is
        // how Excel and Euro-Office find the threaded comment that belongs to the copy.
        // Without them a reader shows the flat text, with no replies, state or times.
        // The ids are those of the threaded part below (`guid(i * 1000 + n)`, n counting
        // entries in the order of the cells).
        let mut head_id: std::collections::BTreeMap<Pos, String> = Default::default();
        {
            let mut n = 0usize;
            for (p, th) in &sh.comments {
                if !th.entries.is_empty() {
                    head_id.insert(*p, guid(i * 1000 + n + 1));
                }
                n += th.entries.len();
            }
        }
        let mut authors: Vec<String> = Vec::new();
        let mut cl = String::new();
        for (p, th) in &sh.comments {
            let (aid, uid) = match head_id.get(p) {
                Some(id) => {
                    authors.push(format!("tc={id}"));
                    (authors.len() - 1, format!(r#" xr:uid="{id}""#))
                }
                None => {
                    let who = th.entries.first().map(|e| e.who.clone()).unwrap_or_default();
                    let k = authors.iter().position(|a| *a == who).unwrap_or_else(|| {
                        authors.push(who);
                        authors.len() - 1
                    });
                    (k, String::new())
                }
            };
            // **写しには筋を一続きにして書く。** 頭だけ書くと、古い
            // 読み手には返信が無かったことになる
            let flat = th.flatten();
            match sh.comment_keep.get(p).filter(|(_, was)| *was == flat) {
                // The text as the file wrote it, with the fonts of its runs
                Some((text, _)) => cl.push_str(&format!(
                    r#"<comment ref="{}" authorId="{aid}"{uid}><text>{text}</text></comment>"#,
                    p.a1()
                )),
                None => cl.push_str(&format!(
                    r#"<comment ref="{}" authorId="{aid}"{uid}><text><r><t xml:space="preserve">{}</t></r></text></comment>"#,
                    p.a1(),
                    esc_xstring(&flat)
                )),
            }
        }
        if authors.is_empty() {
            authors.push(String::new());
        }
        let al: String =
            authors.iter().map(|a| format!("<author>{}</author>", esc(a))).collect();
        put(&format!("xl/comments{}.xml", i + 1), &format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<comments xmlns="{NS}" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision" mc:Ignorable="xr"><authors>{al}</authors><commentList>{cl}</commentList></comments>"#))?;
        let mut shapes = String::new();
        // The shapes of the original drawing that are not comment boxes (form controls)
        // stay in the drawing, with their shape types and id blocks
        let rest = plan
            .legacy
            .as_ref()
            .map(|(_, b)| vml_without_notes(&String::from_utf8_lossy(b)))
            .unwrap_or(VmlRest { idmap: Vec::new(), shapetypes: String::new(), shapes: String::new() });
        // Ids of the boxes kept from the file stay; new ones count on from the highest
        let mut next_id = 1025u32;
        let rest_ids = rest.shapes.match_indices("id=\"_x0000_s").filter_map(|(k, _)| {
            let t = &rest.shapes[k + 12..];
            t[..t.find('"').unwrap_or(0)].parse::<u32>().ok()
        });
        for n in rest_ids {
            // Only the ids of the first block (1024 to 2047) can meet those of the boxes
            if (1025..2048).contains(&n) {
                next_id = next_id.max(n + 1);
            }
        }
        for sp in sh.comment_vml.values() {
            if let Some(i) = sp.find("id=\"_x0000_s") {
                let t = &sp[i + 12..];
                if let Ok(n) = t[..t.find('"').unwrap_or(0)].parse::<u32>() {
                    next_id = next_id.max(n + 1);
                }
            }
        }
        for (n, (p, th)) in sh.comments.iter().enumerate() {
            if let (Some(sp), Some((_, was))) = (sh.comment_vml.get(p), sh.comment_keep.get(p)) {
                if *was == th.flatten() {
                    shapes.push_str(&comment_box_follows(sp, *p));
                    continue;
                }
            }
            let n = n + (next_id - 1025) as usize;
            shapes.push_str(&format!(
                r##"<v:shape id="_x0000_s{}" type="#_x0000_t202" style="position:absolute;margin-left:80pt;margin-top:2pt;width:120pt;height:60pt;z-index:{};visibility:hidden" fillcolor="#ffffe1" o:insetmode="auto"><v:fill color2="#ffffe1"/><x:ClientData ObjectType="Note"><x:MoveWithCells/><x:SizeWithCells/><x:AutoFill>False</x:AutoFill><x:Row>{}</x:Row><x:Column>{}</x:Column></x:ClientData></v:shape>"##,
                1025 + n, n + 1, p.row, p.col
            ));
        }
        let mut idmap = vec!["1".to_string()];
        for d in &rest.idmap {
            if !idmap.contains(d) {
                idmap.push(d.clone());
            }
        }
        let idmap = idmap.join(",");
        put(&format!("xl/drawings/vmlDrawing{}.vml", i + 1), &format!(
            r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="{idmap}"/></o:shapelayout><v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" path="m,l,21600r21600,l21600,xe"><v:stroke joinstyle="miter"/><v:path gradientshapeok="t" o:connecttype="rect"/></v:shapetype>{}{shapes}{}</xml>"#,
            rest.shapetypes, rest.shapes))?;
        // **スレッドの本体。** 近代の Excel はこちらを見るので、
        // 古い写しと**同じ回で必ず一緒に書く** — 片方だけ書き換えると、
        // 直したつもりの文が Excel に映らない(2026-08-13 に実測した穴)
        let mut tc = String::new();
        let mut n = 0usize;
        for (p, th) in &sh.comments {
            let mut parent: Option<String> = None;
            let done = if th.done { r#" done="1""# } else { r#" done="0""# };
            for e in &th.entries {
                n += 1;
                let id = guid(i * 1000 + n);
                let pid = match &parent {
                    Some(x) => format!(r#" parentId="{x}""#),
                    None => String::new(),
                };
                let person = match persons.iter().position(|a| *a == e.who) {
                    Some(k) => guid(900_000 + k),
                    None => guid(900_000),
                };
                // 日付は綴りのまま返す。無ければ書かない(嘘の日付を作らない)
                let dt = if e.when.is_empty() {
                    String::new()
                } else {
                    format!(r#" dT="{}""#, esc(&e.when))
                };
                tc.push_str(&format!(
                    r#"<threadedComment ref="{}"{dt} personId="{person}" id="{id}"{pid}{}><text>{}</text></threadedComment>"#,
                    p.a1(),
                    if parent.is_none() { done } else { "" },
                    esc(&e.text)
                ));
                if parent.is_none() {
                    parent = Some(id);
                }
            }
        }
        put(&format!("xl/threadedComments/threadedComment{}.xml", i + 1), &format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ThreadedComments xmlns="{TCNS}">{tc}</ThreadedComments>"#))?;
    }
    Ok(())
}
