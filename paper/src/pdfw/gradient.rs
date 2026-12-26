//! The gradients of a page: the shading that paints one, and the soft mask that makes it see-through

use super::*;

/// The colour (or the opacity) along a gradient, as the functions `funcs`: `st` has the places
/// (0 to 1) and the values. One exponential function for two stops, or a stitching function over
/// one per pair of stops
fn along<const N: usize>(pdf: &mut Pdf, funcs: &[Ref], st: &[(f32, [f32; N])]) {
    if st.len() <= 2 {
        pdf.exponential_function(funcs[0])
            .domain([0.0, 1.0])
            .c0(st[0].1)
            .c1(st[st.len() - 1].1)
            .n(1.0);
    } else {
        for j in 0..st.len() - 1 {
            pdf.exponential_function(funcs[j + 1])
                .domain([0.0, 1.0])
                .c0(st[j].1)
                .c1(st[j + 1].1)
                .n(1.0);
        }
        pdf.stitching_function(funcs[0])
            .domain([0.0, 1.0])
            .functions(funcs[1..].iter().copied())
            .bounds(st[1..st.len() - 1].iter().map(|s| s.0))
            .encode((0..st.len() - 1).flat_map(|_| [0.0, 1.0]));
    }
}

/// The shading `r` that paints a gradient
pub(super) fn shading(pdf: &mut Pdf, g: &Grad, r: Ref, funcs: &[Ref]) {
    let st: Vec<(f32, [f32; 3])> = grad_stops(g).into_iter().map(|(at, c)| (at, [c.0, c.1, c.2])).collect();
    along(pdf, funcs, &st);
    let mut sh = pdf.function_shading(r);
    sh.color_space().device_rgb();
    sh.function(funcs[0]);
    grad_coords(&mut sh, g);
    sh.finish();
}

/// The opacity of a gradient, on a page of `size` (mm)
pub(super) fn soft_mask(pdf: &mut Pdf, g: &Grad, (_, form, gs, gsh, funcs): &SoftMask, size: (f32, f32)) {
    let st: Vec<(f32, [f32; 1])> = grad_stops_a(g).into_iter().map(|s| (s.0, [s.2])).collect();
    along(pdf, funcs, &st);
    {
        let mut sh = pdf.function_shading(*gsh);
        sh.color_space().device_gray();
        sh.function(funcs[0]);
        grad_coords(&mut sh, g);
        sh.finish();
    }
    let mut mc = Content::new();
    if let Some(m) = grad_matrix(g) {
        mc.save_state();
        mc.transform(m);
        mc.shading(Name(b"Sh"));
        mc.restore_state();
    } else {
        mc.shading(Name(b"Sh"));
    }
    let mbytes = mc.finish();
    {
        let mut f = pdf.form_xobject(*form, &mbytes);
        f.bbox(Rect::new(0.0, 0.0, pt(size.0), pt(size.1)));
        f.group().transparency().isolated(true).color_space().device_gray();
        f.resources().shadings().pair(Name(b"Sh"), *gsh);
        f.finish();
    }
    pdf.ext_graphics(*gs)
        .soft_mask()
        .subtype(pdf_writer::types::MaskType::Luminosity)
        .group(*form);
}
