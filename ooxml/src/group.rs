//! The children of a drawing group (`wpg:wgp`), each in the coordinates of the drawing: the paper
//! side draws them one by one, and an odt is written from them

/// The place a group puts its children: `world = a * child + b` for each
/// axis, plus the flips and turns of the groups above, each about its own centre
#[derive(Clone)]
pub struct GroupXf {
    pub ax: f32,
    pub bx: f32,
    pub ay: f32,
    pub by: f32,
    /// (centre x, centre y, turn), outermost first. A group is flipped before it is turned
    pub rot: Vec<(f32, f32, typeset::Turn)>,
    /// The fill of the group as its element, for the children that take it (`a:grpFill`, ECMA-376
    /// 20.1.8.35). Empty when no group above says one
    pub fill: String,
}

/// The fill a `wpg:grpSpPr` says, as its element. A group that takes the fill of the group around
/// it has that one's, `up`
fn group_fill(gp: &str, up: &str) -> String {
    let kinds = ["a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill", "a:grpFill"];
    let Some((i, n)) = kinds.into_iter().filter_map(|n| tag_at(gp, 0, n).map(|i| (i, n))).min_by_key(|x| x.0) else { return String::new() };
    if n == "a:grpFill" {
        return up.to_string();
    }
    let head = gp[i..].find('>').map_or(gp.len(), |e| i + e + 1);
    let end = if gp[..head].ends_with("/>") { Some(head) } else { tag_end(gp, i, n) };
    end.map_or(String::new(), |e| gp[i..e].to_string())
}

/// `ko` with the fill of its group in the place of `a:grpFill`
fn with_group_fill(ko: &str, fill: &str) -> Option<String> {
    let s = tag_at(ko, 0, "wps:spPr").or_else(|| tag_at(ko, 0, "pic:spPr"))?;
    let e = s + ko[s..].find("</wps:spPr>").or_else(|| ko[s..].find("</pic:spPr>"))?;
    let i = tag_at(&ko[..e], s, "a:grpFill")?;
    let end = i + ko[i..e].find('>')? + 1;
    let end = if ko[..end].ends_with("/>") { end } else { tag_end(ko, i, "a:grpFill")? };
    Some(format!("{}{}{}", &ko[..i], if fill.is_empty() { "<a:noFill/>" } else { fill }, &ko[end..]))
}

impl GroupXf {
    fn x(&self, v: f32) -> f32 {
        self.ax * v + self.bx
    }
    fn y(&self, v: f32) -> f32 {
        self.ay * v + self.by
    }
    /// Turn a child's centre by the turns of the groups above it, and the child itself (`own` is
    /// the turn it has). The innermost group turns first, then the ones outside it
    fn turn(&self, x: f32, y: f32, own: typeset::Turn) -> (f32, f32, typeset::Turn) {
        let (mut p, mut own) = ((x, y), own);
        for (cx, cy, g) in self.rot.iter().rev() {
            let t = g.deg.to_radians();
            let (mut dx, mut dy) = (p.0 - cx, p.1 - cy);
            // (seen in a mirror, a turn goes the other way round)
            if g.flip_h {
                dx = -dx;
                own.flip_h = !own.flip_h;
                own.deg = -own.deg;
            }
            if g.flip_v {
                dy = -dy;
                own.flip_v = !own.flip_v;
                own.deg = -own.deg;
            }
            p = (cx + dx * t.cos() - dy * t.sin(), cy + dx * t.sin() + dy * t.cos());
            own.deg = (own.deg + g.deg).rem_euclid(360.0);
        }
        (p.0, p.1, own)
    }
}

/// The turn an `a:xfrm` names (ECMA-376 20.1.7.6; `rot` in 60000ths of a degree, clockwise): the
/// first one in `sp`
pub fn xfrm_turn(sp: &str) -> typeset::Turn {
    let Some(j) = sp.find("<a:xfrm") else { return typeset::Turn::default() };
    let head = &sp[j..sp[j..].find('>').map(|e| j + e).unwrap_or(sp.len())];
    let on = |k: &str| head.contains(&format!("{k}=\"1\"")) || head.contains(&format!("{k}=\"true\""));
    typeset::Turn {
        deg: xf_num(sp, "<a:xfrm", "rot").map(|v| v / 60_000.0).unwrap_or(0.0),
        flip_h: on("flipH"),
        flip_v: on("flipV"),
    }
}

/// The attribute `key` of the first `tag` in `seg`, as a number
pub fn xf_num(seg: &str, tag: &str, key: &str) -> Option<f32> {
    let i = seg.find(tag)?;
    let e = seg[i..].find('>')? + i;
    let head = &seg[i..e];
    let k = format!("{key}=\"");
    let s = head.find(&k)? + k.len();
    head[s..].find('"').and_then(|e2| head[s..s + e2].parse::<f32>().ok())
}

/// The `a:xfrm` of a group (`wpg:grpSpPr`) read into a place for its
/// children, on top of the place `up` gives the group itself.
///
/// A group's `a:off` and `a:ext` are in the coordinates of the group that
/// holds it, while its `a:chOff` and `a:chExt` name the coordinates its own
/// children are written in (ECMA-376 20.1.7.6)
pub fn group_xf(gp: &str, up: &GroupXf) -> GroupXf {
    let (gx, gy) = (xf_num(gp, "<a:off", "x").unwrap_or(0.0), xf_num(gp, "<a:off", "y").unwrap_or(0.0));
    let (gw, gh) = (xf_num(gp, "<a:ext", "cx").unwrap_or(0.0), xf_num(gp, "<a:ext", "cy").unwrap_or(0.0));
    let (cx0, cy0) =
        (xf_num(gp, "<a:chOff", "x").unwrap_or(0.0), xf_num(gp, "<a:chOff", "y").unwrap_or(0.0));
    let (cw, ch) = (
        xf_num(gp, "<a:chExt", "cx").filter(|v| *v > 0.0).unwrap_or(gw.max(1.0)),
        xf_num(gp, "<a:chExt", "cy").filter(|v| *v > 0.0).unwrap_or(gh.max(1.0)),
    );
    let (sx, sy) = (if cw > 0.0 { gw / cw } else { 1.0 }, if ch > 0.0 { gh / ch } else { 1.0 });
    let mut rot = up.rot.clone();
    let turn = xfrm_turn(gp);
    if !turn.is_none() {
        rot.push((up.x(gx + gw / 2.0), up.y(gy + gh / 2.0), turn));
    }
    GroupXf {
        ax: up.ax * sx,
        bx: up.x(gx) - cx0 * up.ax * sx,
        ay: up.ay * sy,
        by: up.y(gy) - cy0 * up.ay * sy,
        rot,
        fill: group_fill(gp, &up.fill),
    }
}

/// One leaf of a group: its XML and its box in the anchor's coordinates (EMU)
pub struct GroupKo<'a> {
    pub xml: std::borrow::Cow<'a, str>,
    /// the namespace of the leaf, for `a:graphicData uri`
    pub pic: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Walk the children of one group, going into the groups nested in it
pub fn group_leaves<'a>(body: &'a str, xf: &GroupXf, out: &mut Vec<GroupKo<'a>>) {
    let mut at = 0usize;
    // Where each kind of child is next found. A kind that is not found again is not looked for
    // again: a group of thousands of shapes with no picture in it scanned the rest of the text for
    // `pic:pic` at every child (a flyer of Word's with 5,000 shapes took 20 s here)
    let mut found: [Option<Option<usize>>; 3] = [None; 3];
    for _ in 0..4096 {
        let kinds = [("wpg:grpSp", 0u8), ("wps:wsp", 1), ("pic:pic", 2)];
        let next = kinds
            .into_iter()
            .filter_map(|(n, k)| {
                let slot = &mut found[k as usize];
                if !matches!(slot, Some(Some(i)) if *i >= at) && !matches!(slot, Some(None)) {
                    *slot = Some(tag_at(body, at, n));
                }
                slot.flatten().map(|i| (i, n, k))
            })
            .min_by_key(|(i, _, _)| *i);
        let Some((s, name, kind)) = next else { return };
        let Some(e) = tag_end(body, s, name) else { return };
        let ko = &body[s..e];
        at = e;
        if kind == 0 {
            // a nested group: read its own place, then walk its children
            let Some(gp_i) = ko.find("<wpg:grpSpPr") else { continue };
            let gp_e = ko[gp_i..].find("</wpg:grpSpPr>").map(|x| gp_i + x).unwrap_or(ko.len());
            let inner = group_xf(&ko[gp_i..gp_e], xf);
            group_leaves(&ko[gp_e..], &inner, out);
            continue;
        }
        // a shape or a picture: its `a:xfrm` sits in `wps:spPr` / `pic:spPr`
        let sp_i = ko.find("<wps:spPr").or_else(|| ko.find("<pic:spPr")).unwrap_or(0);
        let sp = &ko[sp_i..];
        let (ox, oy) =
            (xf_num(sp, "<a:off", "x").unwrap_or(0.0), xf_num(sp, "<a:off", "y").unwrap_or(0.0));
        let (ow, oh) =
            (xf_num(sp, "<a:ext", "cx").unwrap_or(0.0), xf_num(sp, "<a:ext", "cy").unwrap_or(0.0));
        let (w, h) = (ow * xf.ax, oh * xf.ay);
        let own = xfrm_turn(sp);
        let (cx, cy, turned) = xf.turn(xf.x(ox) + w / 2.0, xf.y(oy) + h / 2.0, own);
        let filled = with_group_fill(ko, &xf.fill);
        let mut xml = filled.map_or(std::borrow::Cow::Borrowed(ko), std::borrow::Cow::Owned);
        if turned != own {
            // The child is drawn on its own from here on, so it takes the turns of its groups along
            let ko = xml.as_ref();
            if let Some(i) = ko[sp_i..].find("<a:xfrm").map(|i| sp_i + i) {
                if let Some(e) = ko[i..].find('>').map(|e| i + e) {
                    let flips = [(turned.flip_h, "flipH"), (turned.flip_v, "flipV")].iter().filter(|f| f.0).map(|f| format!(r#" {}="1""#, f.1)).collect::<String>();
                    let tag = format!(r#"<a:xfrm rot="{}"{flips}"#, (turned.deg * 60_000.0).round() as i64);
                    xml = std::borrow::Cow::Owned(format!("{}{tag}{}", &ko[..i], &ko[e..]));
                }
            }
        }
        out.push(GroupKo { xml, pic: kind == 2, x: cx - w / 2.0, y: cy - h / 2.0, w, h });
    }
}

/// Find `<{name}` where it opens an element (the next character is `>`,
/// `/` or a space), from `from` on
pub fn tag_at(s: &str, from: usize, name: &str) -> Option<usize> {
    let pat = format!("<{name}");
    let mut at = from;
    loop {
        let i = s[at..].find(&pat)? + at;
        match s[i + pat.len()..].chars().next() {
            Some('>') | Some('/') | Some(' ') => return Some(i),
            None => return None,
            _ => at = i + pat.len(),
        }
    }
}

/// The byte just past `</{name}>` that closes the element opening at `i`,
/// counting elements of the same name nested inside it
pub fn tag_end(s: &str, i: usize, name: &str) -> Option<usize> {
    let close = format!("</{name}>");
    let mut depth = 1usize;
    let mut at = i + 1 + name.len();
    for _ in 0..4096 {
        let c = s[at..].find(&close).map(|e| at + e)?;
        match tag_at(s, at, name) {
            Some(o) if o < c => {
                depth += 1;
                at = o + 1 + name.len();
            }
            _ => {
                depth -= 1;
                at = c + close.len();
                if depth == 0 {
                    return Some(at);
                }
            }
        }
    }
    None
}
