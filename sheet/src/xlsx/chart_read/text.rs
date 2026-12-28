//! Text of a chart: the looks from `c:txPr` and the rich text of a title (`c:rich`).
//! Both are DrawingML text bodies (ECMA-376 21.1.2).
use super::*;
use super::parse::resolve_colour;

/// The look of text. A field that the file does not name is `None` and comes from the parent
#[derive(Default, Clone, Debug, PartialEq)]
pub(super) struct Look {
    /// Size in pt (`a:defRPr@sz` and `a:rPr@sz` are hundredths of a point)
    pub(super) sz: Option<f32>,
    pub(super) bold: Option<bool>,
    pub(super) color: Option<String>,
    /// A typeface written by name. Theme references (`+mn-lt`) are left out
    pub(super) font: Option<String>,
}

impl Look {
    /// This look, with what it does not name taken from `parent`
    pub(super) fn over(&self, parent: &Look) -> Look {
        Look {
            sz: self.sz.or(parent.sz),
            bold: self.bold.or(parent.bold),
            color: self.color.clone().or_else(|| parent.color.clone()),
            font: self.font.clone().or_else(|| parent.font.clone()),
        }
    }
}

#[derive(Default, Clone, Debug)]
pub(super) struct Para {
    pub(super) align: Option<book::HAlign>,
    /// `a:pPr/a:defRPr`
    pub(super) def: Look,
    pub(super) runs: Vec<(String, Look)>,
}

#[derive(Default, Clone, Debug)]
pub(super) struct Body {
    /// `a:bodyPr@rot` in degrees, clockwise. -60000000 means that the file names none
    pub(super) rot: Option<f32>,
    pub(super) paras: Vec<Para>,
}

impl Body {
    /// The look that a `c:txPr` gives: the default run properties of its first paragraph
    pub(super) fn look(&self) -> Look {
        self.paras.first().map(|p| p.def.clone()).unwrap_or_default()
    }
}

/// The parts of run properties that hold colours other than the fill of the text (21.1.2.3.9)
const OTHER_COLOURS: [&[u8]; 6] = [b"ln", b"effectLst", b"effectDag", b"highlight", b"uLn", b"uFill"];

fn rotation(e: &BytesStart) -> Option<f32> {
    let v: f32 = attr(e, "rot")?.parse().ok()?;
    (v > -59_000_000.0).then_some(v / 60000.0)
}

fn run_look(e: &BytesStart) -> Look {
    Look {
        sz: attr(e, "sz").and_then(|v| v.parse::<f32>().ok()).filter(|v| (1.0..=400_000.0).contains(v)).map(|v| v / 100.0),
        bold: attr(e, "b").map(|v| v == "1" || v == "true"),
        ..Look::default()
    }
}

/// Reads a text body up to the end of the element `end` (`txPr` or `rich`)
pub(super) fn read_body(r: &mut Reader<&[u8]>, theme: &[String], end: &[u8]) -> Body {
    let mut b = BodyReader::default();
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => b.start(&e, local(e.name().as_ref()), theme, false),
            Ok(Event::Empty(e)) => b.start(&e, local(e.name().as_ref()), theme, true),
            Ok(Event::Text(t)) if b.in_text => {
                let s = t.unescape().map(|c| c.to_string()).unwrap_or_default();
                if let Some((text, _)) = b.body.paras.last_mut().and_then(|p| p.runs.last_mut()) {
                    text.push_str(&s);
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                let n = local(name.as_ref());
                if n == end {
                    break;
                }
                b.end(n);
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    b.finish()
}

#[derive(Default)]
struct BodyReader {
    body: Body,
    /// The run properties that are open: `true` for `a:defRPr`, `false` for `a:rPr`
    props: Option<bool>,
    /// Inside `a:ln`, `a:effectLst` or another part of the run properties whose colour is not
    /// the colour of the text: how many of them are open
    other: usize,
    in_text: bool,
    /// The colour that is being read, with its transforms
    colour: Option<(String, Vec<(String, f32)>)>,
}

impl BodyReader {
    fn look(&mut self) -> Option<&mut Look> {
        let p = self.body.paras.last_mut()?;
        match self.props? {
            true => Some(&mut p.def),
            false => p.runs.last_mut().map(|r| &mut r.1),
        }
    }

    fn start(&mut self, e: &BytesStart, n: &[u8], theme: &[String], empty: bool) {
        match n {
            b"bodyPr" => self.body.rot = rotation(e),
            b"p" => self.body.paras.push(Para::default()),
            b"pPr" => {
                if let Some(p) = self.body.paras.last_mut() {
                    p.align = attr(e, "algn").map(|v| match v.as_str() {
                        "l" => book::HAlign::Left,
                        "r" => book::HAlign::Right,
                        _ => book::HAlign::Center,
                    });
                }
            }
            b"r" | b"fld" => {
                if let Some(p) = self.body.paras.last_mut() {
                    p.runs.push((String::new(), Look::default()));
                }
            }
            // A line break starts a new line of the same paragraph
            b"br" => {
                if let Some(p) = self.body.paras.last() {
                    let next = Para { align: p.align, def: p.def.clone(), runs: Vec::new() };
                    self.body.paras.push(next);
                }
            }
            b"t" => self.in_text = !empty,
            b"defRPr" | b"rPr" => {
                self.props = Some(n == b"defRPr");
                if let Some(l) = self.look() {
                    *l = run_look(e);
                }
                if empty {
                    self.props = None;
                }
            }
            n if OTHER_COLOURS.contains(&n) => self.other += usize::from(!empty),
            b"latin" | b"ea" if self.props.is_some() => {
                let face = attr(e, "typeface").filter(|f| !f.is_empty() && !f.starts_with('+'));
                if let Some(l) = self.look() {
                    // The East Asian face draws Japanese text, so it wins
                    if n == b"ea" && face.is_some() || l.font.is_none() {
                        l.font = face;
                    }
                }
            }
            b"srgbClr" | b"schemeClr" | b"sysClr" if self.props.is_some() && self.other == 0 => {
                if let Some(base) = resolve_colour(e, n, theme) {
                    self.colour = Some((base, Vec::new()));
                    if empty {
                        self.put_colour();
                    }
                }
            }
            _ => {
                if let Some((_, mods)) = &mut self.colour {
                    let v = attr(e, "val").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 100000.0;
                    mods.push((String::from_utf8_lossy(n).into_owned(), v));
                }
            }
        }
    }

    fn put_colour(&mut self) {
        let Some((base, mods)) = self.colour.take() else { return };
        let mods: Vec<(&str, f32)> = mods.iter().map(|(n, v)| (n.as_str(), *v)).collect();
        let c = if mods.is_empty() { base } else { book::theme::dml_color(&base, &mods) };
        if let Some(l) = self.look() {
            l.color = Some(c);
        }
    }

    fn end(&mut self, n: &[u8]) {
        match n {
            b"srgbClr" | b"schemeClr" | b"sysClr" => self.put_colour(),
            b"defRPr" | b"rPr" => self.props = None,
            n if OTHER_COLOURS.contains(&n) => self.other = self.other.saturating_sub(1),
            b"t" => self.in_text = false,
            _ => {}
        }
    }

    fn finish(self) -> Body {
        self.body
    }
}
