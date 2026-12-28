//! The conditional formats that stand in the Excel 2010 extension of a sheet (`x14:cfRule`,
//! [MS-XLSX] 2.6.13): rules that name other sheets, icon sets of one's own icons and the three sets
//! that ECMA-376 does not have

use super::*;
use crate::xlsx::read::{tag_attrs, x14_look};
use book::{CondKind, CondRule};

fn icon_set(r: &CondRule) -> Option<&str> {
    match r.kind.visual().unwrap_or(&r.kind) {
        CondKind::Icons(name) => Some(name),
        _ => None,
    }
}

pub(super) fn is_x14(r: &CondRule) -> bool {
    let o = &r.look.opts;
    let new_set = icon_set(r).is_some_and(|n| !o.icons.is_empty() || matches!(n, "3Stars" | "3Triangles" | "5Boxes"));
    // A rule that names an extension kept as it was read stands beside it
    o.x14_id.is_none() && (o.x14.is_some() || new_set)
}

/// The rule for the extension, from the element `plain` that would stand in the sheet itself
pub(super) fn rule(plain: &str, r: &CondRule, sqref: &str, n: usize, theme: &[String]) -> String {
    let o = &r.look.opts;
    // A `>` inside an attribute does not end the tag
    let mut quoted = false;
    let end = plain.find(|c: char| {
        quoted ^= c == '"';
        c == '>' && !quoted
    });
    let (head, rest) = end.map_or((plain, ""), |i| (&plain[..i], &plain[i + 1..]));
    let head = head.trim_end_matches('/').trim_end();
    let attrs: Vec<String> = tag_attrs(head)
        .into_iter()
        .filter(|(k, _)| k != "dxfId")
        .map(|(k, v)| format!(r#" {k}="{v}""#))
        .collect();
    let rest = rest.strip_suffix("</cfRule>").unwrap_or(rest);
    let body = match icon_set(r) {
        Some(name) => icons(name, rest, o),
        None => {
            // The `dxf` of the file while the look is still that of the file
            let own = o.x14.as_deref().filter(|x| {
                let read = x14_look(x, theme).unwrap_or_default();
                read.dxf_part() == r.look.dxf_part()
            });
            let dxf = own.map_or_else(|| format!("<x14:dxf>{}</x14:dxf>", styles_out::dxf_inner(&r.look, theme)), String::from);
            rest.replace("<formula>", "<xm:f>").replace("</formula>", "</xm:f>") + &dxf
        }
    };
    let id = format!("{{00000000-0000-4000-8000-{n:012X}}}");
    format!(
        r#"<x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule{} id="{id}">{body}</x14:cfRule><xm:sqref>{sqref}</xm:sqref></x14:conditionalFormatting>"#,
        attrs.concat()
    )
}

/// The `x14:iconSet`, with the points of the `iconSet` in `plain`
fn icons(name: &str, plain: &str, o: &book::CondOpts) -> String {
    let mut out = format!(r#"<x14:iconSet iconSet="{name}""#);
    for (on, a) in [(o.hide_value, r#" showValue="0""#), (o.not_percent, r#" percent="0""#), (o.reverse, r#" reverse="1""#), (!o.icons.is_empty(), r#" custom="1""#)] {
        if on {
            out.push_str(a);
        }
    }
    out.push('>');
    for (i, _) in plain.match_indices("<cfvo ") {
        let at = tag_attrs(plain[i..].split("/>").next().unwrap_or(""));
        let get = |k: &str| at.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let gte = if get("gte") == Some("0") { r#" gte="0""# } else { "" };
        out.push_str(&format!(r#"<x14:cfvo type="{}"{gte}><xm:f>{}</xm:f></x14:cfvo>"#, get("type").unwrap_or("percent"), get("val").unwrap_or("0")));
    }
    for (set, i) in &o.icons {
        out.push_str(&format!(r#"<x14:cfIcon iconSet="{}" iconId="{i}"/>"#, esc(set)));
    }
    out + "</x14:iconSet>"
}
