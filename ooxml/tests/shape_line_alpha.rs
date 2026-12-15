//! The opacity of a shape's outline is its own (`a:ln` > fill > `a:alpha`, ECMA-376
//! 20.1.2.2.24), not the opacity of the shape's fill. `a14:hiddenFill` and
//! `a14:hiddenLine` are fallbacks for consumers without the property and are not read.

fn shape(sppr: &str) -> book::SheetShape {
    let a = format!(
        r#"<wp:anchor xmlns:wp="x" xmlns:a="y" xmlns:wps="z">
<wp:extent cx="1828800" cy="914400"/>
<wps:wsp><wps:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{sppr}</wps:spPr></wps:wsp></wp:anchor>"#
    );
    ooxml::foreign_shape_with(&a, &[], &[]).expect("shape not read").look
}

#[test]
fn a_transparent_fill_leaves_the_outline_opaque() {
    let sp = shape(
        r#"<a:solidFill><a:srgbClr val="FFFFFF"><a:alpha val="0"/></a:srgbClr></a:solidFill><a:ln w="9525"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln>"#,
    );
    assert_eq!(sp.alpha, 0.0);
    assert_eq!(sp.line_alpha, Some(1.0));
}

#[test]
fn the_outline_takes_the_alpha_inside_a_ln() {
    let sp = shape(
        r#"<a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill><a:ln w="9525"><a:solidFill><a:srgbClr val="000000"><a:alpha val="40000"/></a:srgbClr></a:solidFill></a:ln>"#,
    );
    assert_eq!(sp.alpha, 1.0);
    assert_eq!(sp.line_alpha, Some(0.4));
}

#[test]
fn hidden_fill_and_hidden_line_do_not_make_the_shape_transparent() {
    let sp = shape(
        r#"<a:noFill/><a:ln w="9525"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:extLst><a:ext uri="{x}"><a14:hiddenLine><a:solidFill><a:srgbClr val="000000"><a:alpha val="0"/></a:srgbClr></a:solidFill></a14:hiddenLine></a:ext></a:extLst></a:ln><a:extLst><a:ext uri="{y}"><a14:hiddenFill><a:solidFill><a:srgbClr val="FFFFFF"><a:alpha val="0"/></a:srgbClr></a:solidFill></a14:hiddenFill></a:ext></a:extLst>"#,
    );
    assert_eq!(sp.line_alpha, Some(1.0));
    assert_eq!(sp.alpha, 1.0);
}
