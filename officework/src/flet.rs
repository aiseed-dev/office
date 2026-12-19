//! **officework as the window of a Flet program** (DESIGN "検討: officework を
//! Flet の画面側にする"; the rules are in docs/design/flet-client.ja.adoc).
//!
//! Flet starts its client as `flet <page url> <pid file> [assets]`. When
//! officework is started that way (Flet finds it through `FLET_VIEW_PATH`,
//! under the name `flet`), it writes the pid file, connects to the page as
//! the client, keeps the control tree the Python side sends, and ends when
//! the Python side closes the socket.
//!
//! What is drawn (step 3, 2026-10-17): Page, View, Column, Row, Text,
//! Button and TextField, with the properties the Dart client reads
//! (`packages/flet/lib/src/controls/*.dart`). A button's click, a field's
//! change and submit go to Python as events; a field's value is written back
//! with UPDATE_CONTROL_PROPS; the window's size is written to the Page. A
//! control of any other type is drawn as its name, so that a program using
//! one sees what is missing rather than nothing.
//!
//! Step 5 added ListView and Icon, the Sheet and Doc controls (`parts.rs`),
//! Divider, Container and Card (`boxes.rs`), Checkbox, Switch, Radio and
//! RadioGroup with the keyboard moving between them (`form.rs`), VerticalDivider
//! and ListTile (`tile.rs`), Dropdown (`dropdown.rs`), DataTable (`table.rs`),
//! Markdown (`markdown.rs`, the parser is `typeset::md`) and DatePicker (`date_picker.rs`),
//! which opens in the modal layer of `dialog.rs`.
//!
//! Step 6 (2026-12-19) added Stack, GestureDetector and KeyboardListener (`stack.rs`),
//! Canvas (`canvas.rs`) and the FilePicker service, which a `Form` of `officework.flet`
//! needs to be drawn as pages in this window the way it is in Flet's own.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use gpui::{
    div, prelude::*, px, size, AnyElement, App, Bounds, Context, ElementInputHandler, Entity, EntityInputHandler,
    FocusHandle, FontWeight, KeyDownEvent, SharedString, UTF16Selection, Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use typeset::Editor;
use ui::{handler, HasEditor};

mod boxes;
mod canvas;
mod date_picker;
mod dialog;
mod dropdown;
mod field;
mod form;
mod markdown;
mod palette;
mod parts;
mod scroll;
mod stack;
mod table;
mod tile;

use fletview::client::{apply, page_props};
use fletview::message::RegisterResponse;
use fletview::{Client, Control, ControlId, Incoming, Sender, Tree, Value};

/// The arguments Flet starts the client with
pub struct Args {
    pub url: String,
    pub pid_file: PathBuf,
    /// The assets folder; used once images are drawn
    #[allow(dead_code)]
    pub assets: Option<PathBuf>,
}

#[cfg(unix)]
fn is_socket(path: &str) -> bool {
    use std::os::unix::fs::FileTypeExt;
    std::fs::metadata(path).map(|m| m.file_type().is_socket()).unwrap_or(false)
}

#[cfg(not(unix))]
fn is_socket(_path: &str) -> bool {
    false
}

/// Recognises `officework <url> <pid file> [assets]`: the first argument is
/// `tcp://host:port` or a Unix socket, and a pid file follows. A document
/// path never looks like that.
pub fn parse(args: &[String]) -> Option<Args> {
    let url = args.get(1)?;
    let pid_file = args.get(2)?;
    if !(url.starts_with("tcp://") || is_socket(url)) {
        return None;
    }
    Some(Args { url: url.clone(), pid_file: PathBuf::from(pid_file), assets: args.get(3).map(PathBuf::from) })
}

fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

/// What the socket thread hands to the window
enum Event {
    Registered(RegisterResponse, Sender),
    In(Incoming),
    /// The socket closed or failed; the text says which
    Ended(String),
}

type Queue = Arc<Mutex<Vec<Event>>>;

const WIDTH: f32 = 800.0;
const HEIGHT: f32 = 600.0;
/// Material's default body text, which Flet's Text uses
const TEXT_PX: f32 = 14.0;
/// Its line height as a multiple of the font size (Material 3's bodyMedium)
const TEXT_LINE: f32 = 1.43;

/// The fonts Flutter draws text with on Linux: the Helsinki typography's
/// `fontFamilyFallback` (`typography.dart`), those that are installed, in
/// order, and the system's fallback for the language, which draws the
/// characters none of them has (kana and kanji). Each comes with the family
/// name gpui knows it by.
#[cfg(target_os = "linux")]
struct LineFonts {
    chain: Vec<(String, typeset::font::MetricFace)>,
    /// Whether `chain[i]` has a static face (not an instance of a variable font)
    /// for the weights from semibold up. gpui cannot draw a weight of a variable
    /// font, so a family without such a face draws bold text in regular weight.
    bold: Vec<bool>,
    fallback: Option<(String, typeset::font::MetricFace)>,
}

/// Whether a font file is a variable font (it has an `fvar` table)
#[cfg(target_os = "linux")]
fn is_variable_font(path: &std::path::Path, index: u32) -> bool {
    let Ok(data) = std::fs::read(path) else { return false };
    let u32_at = |at: usize| data.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    // A collection (ttc) points to the table directory of each of its fonts
    let dir = if data.starts_with(b"ttcf") { u32_at(12 + 4 * index as usize).unwrap_or(0) } else { 0 };
    let Some(n) = data.get(dir + 4..dir + 6).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize) else { return false };
    (0..n).any(|i| data.get(dir + 12 + 16 * i..dir + 16 + 16 * i) == Some(b"fvar".as_slice()))
}

/// Whether a family has a static face of semibold or heavier
#[cfg(target_os = "linux")]
fn has_static_bold(name: &str) -> bool {
    typeset::font::faces(name).iter().any(|f| f.weight >= 600 && !f.italic && !is_variable_font(&f.path, f.index))
}

#[cfg(target_os = "linux")]
fn line_fonts() -> &'static LineFonts {
    static FONTS: std::sync::OnceLock<LineFonts> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        const CHAIN: [&str; 7] = ["Roboto", "Ubuntu", "Adwaita Sans", "Cantarell", "DejaVu Sans", "Liberation Sans", "Arial"];
        let open = |f: &typeset::font::Family| typeset::font::MetricFace::open(f).map(|m| (f.ascii.clone(), m));
        let chain: Vec<_> = CHAIN.iter().filter_map(|n| typeset::font::resolve(n)).filter_map(open).collect();
        let bold = chain.iter().map(|(n, _)| has_static_bold(n)).collect();
        let fallback = typeset::font::fallback().and_then(open);
        LineFonts { chain, bold, fallback }
    })
}

/// The font families a Flet page draws its text with: the first installed
/// family of Flutter's list is the font, and the rest of the list and the
/// system's fallback for the language come after it, for the characters the
/// first one lacks (kana and kanji). `None` where Flutter's list does not
/// apply (off Linux) or none of the families is installed; the text then
/// uses gpui's default font.
#[cfg(target_os = "linux")]
fn page_font() -> Option<gpui::Font> {
    page_font_first(None)
}

/// The page font with the family `first` (an index into Flutter's list) put
/// first, and the others after it in their order
#[cfg(target_os = "linux")]
fn page_font_first(first: Option<usize>) -> Option<gpui::Font> {
    use gpui::{FontFallbacks, FontFeatures, FontStyle};
    let f = line_fonts();
    let mut names: Vec<String> = f.chain.iter().map(|(n, _)| n.clone()).collect();
    names.extend(f.fallback.iter().map(|(n, _)| n.clone()));
    if let Some(i) = first.filter(|i| *i < f.chain.len()) {
        let n = names.remove(i);
        names.insert(0, n);
    }
    names.dedup();
    let family = names.first()?.clone();
    let rest = names.split_off(1);
    Some(gpui::Font {
        family: family.into(),
        features: FontFeatures::default(),
        fallbacks: (!rest.is_empty()).then(|| FontFallbacks::from_fonts(rest)),
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    })
}

#[cfg(not(target_os = "linux"))]
fn page_font() -> Option<gpui::Font> {
    None
}

/// The font a block of text is drawn with at `weight`, for text that goes
/// through gpui's own font fallback (a TextField's text, a label, a table
/// heading). Where the page font's first family has no static face for the
/// weight, the first family of Flutter's list that has one is put first, so
/// that Latin bold text is drawn bold; kana and kanji fall to the system's
/// font as before. `None` when the page font already does it.
#[cfg(target_os = "linux")]
fn weighted_font(weight: FontWeight) -> Option<gpui::Font> {
    let f = line_fonts();
    if weight.0 < FontWeight::SEMIBOLD.0 || f.bold.first() != Some(&false) {
        return None;
    }
    let j = f.bold.iter().position(|b| *b)?;
    let mut font = page_font_first(Some(j))?;
    font.weight = weight;
    Some(font)
}

#[cfg(not(target_os = "linux"))]
fn weighted_font(_: FontWeight) -> Option<gpui::Font> {
    None
}

/// `font_weight`, and for the weights a variable-only family cannot draw,
/// the font of [`weighted_font`]. Call it before `italic`, which `font` resets.
fn weighted<T: gpui::Styled>(d: T, w: FontWeight) -> T {
    match weighted_font(w) {
        Some(font) => d.font(font),
        None => d.font_weight(w),
    }
}

fn page_font_cached() -> Option<gpui::Font> {
    static FONT: std::sync::OnceLock<Option<gpui::Font>> = std::sync::OnceLock::new();
    FONT.get_or_init(page_font).clone()
}

/// The line height Flutter gives a Text when its characters come from more
/// than one font. With a height multiplier and an even leading distribution,
/// each font in a line gets ascent' = (H + A - D) / 2 and descent' =
/// (H - A + D) / 2 (H = size x 1.43; A and D from the font), and the line
/// takes the largest of each. So a line that mixes fonts is taller than H
/// by size x (the largest A - D minus the smallest) / 2; the ascent and the
/// descent are rounded to whole pixels (Skia's rounding of line metrics).
/// `None` when one font draws it all (the line is H), or off Linux, where
/// Flutter uses other fonts.
#[cfg(target_os = "linux")]
fn mixed_line_height(text: &str, size: f32) -> Option<f32> {
    let f = line_fonts();
    if f.chain.is_empty() {
        return None;
    }
    let mut used = vec![false; f.chain.len() + 1];
    for c in text.chars().filter(|c| !c.is_control()) {
        let at = f.chain.iter().position(|(_, m)| m.has_glyph(c)).unwrap_or(f.chain.len());
        used[at] = true;
    }
    let h = size * TEXT_LINE;
    let (mut asc, mut desc, mut n) = (f32::MIN, f32::MIN, 0);
    for (i, _) in used.iter().enumerate().filter(|(_, u)| **u) {
        let Some((_, m)) = f.chain.get(i).or(f.fallback.as_ref()) else { continue };
        let span = size * (m.ascent_em - m.descent_em);
        asc = asc.max((h + span) / 2.0);
        desc = desc.max((h - span) / 2.0);
        n += 1;
    }
    // Skia rounds the ascent and the descent of a line to whole pixels
    (n > 1).then(|| asc.round() + desc.round())
}

#[cfg(not(target_os = "linux"))]
fn mixed_line_height(_text: &str, _size: f32) -> Option<f32> {
    None
}

/// The index in Flutter's list of the font that draws `c` at `weight`: the
/// first font that has the character, else the system's fallback (the index
/// after the list). From semibold up, a font without a static face for the
/// weight (a variable font, which gpui cannot draw a weight of) gives the
/// character to the next font of the list that has the character and such a
/// face. Flutter would draw the variable font's own bold instance.
#[cfg(target_os = "linux")]
fn drawn_by(f: &LineFonts, c: char, weight: FontWeight) -> usize {
    let i = f.chain.iter().position(|(_, m)| m.has_glyph(c)).unwrap_or(f.chain.len());
    if weight.0 < FontWeight::SEMIBOLD.0 || f.bold.get(i) != Some(&false) {
        return i;
    }
    (i + 1..f.chain.len()).find(|j| f.bold[*j] && f.chain[*j].1.has_glyph(c)).unwrap_or(i)
}

/// The text of a bold Text as runs, each in the font Flutter draws it with
/// (see [`drawn_by`]), so that Japanese characters take the bold face of the
/// fallback family and Latin ones the bold face of a family that has one.
/// gpui takes the weight of a fallback from the first font's face, which is
/// not bold when that font is a variable one (Cantarell), so the weight does
/// not reach the fallback otherwise. `None` when the first font draws all of
/// it, or off Linux.
#[cfg(target_os = "linux")]
fn font_runs(text: &str, weight: FontWeight, italic: bool, color: gpui::Hsla) -> Option<Vec<gpui::TextRun>> {
    use gpui::{Font, FontFeatures, FontStyle, TextRun};
    let f = line_fonts();
    let at = |c: char| drawn_by(f, c, weight);
    let mut runs: Vec<(usize, usize)> = Vec::new(); // (font index, bytes)
    for c in text.chars() {
        let i = if c.is_control() { runs.last().map_or(0, |r| r.0) } else { at(c) };
        match runs.last_mut() {
            Some(r) if r.0 == i => r.1 += c.len_utf8(),
            _ => runs.push((i, c.len_utf8())),
        }
    }
    // Text the first font draws all by itself needs no runs
    if runs.iter().all(|r| r.0 == 0) {
        return None;
    }
    let style = if italic { FontStyle::Italic } else { FontStyle::Normal };
    runs.into_iter()
        .map(|(i, len)| {
            let family = f.chain.get(i).or(f.fallback.as_ref()).map(|(n, _)| n.clone())?;
            Some(TextRun {
                len,
                font: Font { family: family.into(), features: FontFeatures::default(), fallbacks: None, weight, style },
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            })
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn font_runs(_: &str, _: FontWeight, _: bool, _: gpui::Hsla) -> Option<Vec<gpui::TextRun>> {
    None
}

/// The colour roles of Flet's default theme: Flutter's
/// `ColorScheme.fromSeed(Colors.blue)` (`utils/theme.dart`, `parseTheme`),
/// light and dark. The values were read from swatches drawn by the real
/// Flet 1.0.4 client on Linux (2026-10-17).
struct Scheme {
    primary: u32,
    on_primary: u32,
    primary_container: u32,
    on_primary_container: u32,
    secondary: u32,
    on_secondary: u32,
    secondary_container: u32,
    on_secondary_container: u32,
    tertiary: u32,
    on_tertiary: u32,
    error: u32,
    on_error: u32,
    error_container: u32,
    surface: u32,
    on_surface: u32,
    on_surface_variant: u32,
    surface_container_lowest: u32,
    surface_container_low: u32,
    surface_container: u32,
    surface_container_high: u32,
    surface_container_highest: u32,
    outline: u32,
    outline_variant: u32,
    inverse_surface: u32,
    on_inverse_surface: u32,
}

const LIGHT: Scheme = Scheme {
    primary: 0x36618E,
    on_primary: 0xFFFFFF,
    primary_container: 0xD1E4FF,
    on_primary_container: 0x194975,
    secondary: 0x535F70,
    on_secondary: 0xFFFFFF,
    secondary_container: 0xD7E3F7,
    on_secondary_container: 0x3B4858,
    tertiary: 0x6B5778,
    on_tertiary: 0xFFFFFF,
    error: 0xBA1A1A,
    on_error: 0xFFFFFF,
    error_container: 0xFFDAD6,
    surface: 0xF8F9FF,
    on_surface: 0x191C20,
    on_surface_variant: 0x43474E,
    surface_container_lowest: 0xFFFFFF,
    surface_container_low: 0xF2F3FA,
    surface_container: 0xECEEF4,
    surface_container_high: 0xE6E8EE,
    surface_container_highest: 0xE1E2E8,
    outline: 0x73777F,
    outline_variant: 0xC3C7CF,
    inverse_surface: 0x2E3135,
    on_inverse_surface: 0xEFF0F7,
};

const DARK: Scheme = Scheme {
    primary: 0xA0CAFD,
    on_primary: 0x003258,
    primary_container: 0x194975,
    on_primary_container: 0xD1E4FF,
    secondary: 0xBBC7DB,
    on_secondary: 0x253140,
    secondary_container: 0x3B4858,
    on_secondary_container: 0xD7E3F7,
    tertiary: 0xD6BEE4,
    on_tertiary: 0x3B2948,
    error: 0xFFB4AB,
    on_error: 0x690005,
    error_container: 0x93000A,
    surface: 0x111418,
    on_surface: 0xE1E2E8,
    on_surface_variant: 0xC3C7CF,
    surface_container_lowest: 0x0B0E13,
    surface_container_low: 0x191C20,
    surface_container: 0x1D2024,
    surface_container_high: 0x272A2F,
    surface_container_highest: 0x32353A,
    outline: 0x8D9199,
    outline_variant: 0x43474E,
    inverse_surface: 0xE1E2E8,
    on_inverse_surface: 0x2E3135,
};

/// What a control sits in. Flutter gives a child bounded or unbounded room
/// per axis: a Column bounds the width and leaves the height unbounded, a
/// Row the other way round, a View (the page) is a Column that fills the
/// window: it bounds the width and leaves the height unbounded, and is a
/// column for `expand`. A Button's content is bounded both ways with no
/// `expand`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Parent {
    Bounded,
    View,
    Column,
    Row,
    /// The child of a Container or a Card: bounded or not on each axis (width,
    /// height) as the box's own parent leaves it, and no `expand`
    Box(bool, bool),
}

impl Parent {
    fn bounds_width(self) -> bool {
        match self {
            Parent::Row => false,
            Parent::Box(w, _) => w,
            _ => true,
        }
    }
    fn bounds_height(self) -> bool {
        match self {
            Parent::Column | Parent::View => false,
            Parent::Box(_, h) => h,
            _ => true,
        }
    }
    /// The axis `expand` grows along
    fn expand_axis(self) -> Option<Parent> {
        match self {
            Parent::Bounded | Parent::Box(..) => None,
            Parent::View | Parent::Column => Some(Parent::Column),
            Parent::Row => Some(Parent::Row),
        }
    }
}

use field::Field;

/// The window of a Flet page
struct FletView {
    tree: Tree,
    sender: Option<Sender>,
    status: String,
    title: String,
    fields: HashMap<ControlId, Field>,
    /// The field that has the keyboard
    focused: Option<ControlId>,
    /// An editor to hand out when no field is focused
    scratch: Editor,
    /// The window size last written to the Page
    reported: Option<(f32, f32)>,
    /// Whether the system asks for dark colours (Flutter's
    /// `platformBrightness`), and what was last written to the Page
    dark: bool,
    reported_dark: bool,
    /// A TextField Python asked to focus (its `focus()` method, or `autofocus`): the
    /// window takes it when it is next drawn
    pending_focus: Option<ControlId>,
    /// The size and colour an Icon takes when it names none (Flutter's
    /// IconTheme): set by a Button while its content is drawn
    icon_theme: std::cell::Cell<Option<(f32, gpui::Rgba)>>,
    /// Each ListView's scroll position, and the items it had when it was last
    /// pinned to its end (`auto_scroll`)
    lists: std::cell::RefCell<HashMap<ControlId, scroll::Scroller>>,
    /// The views of the Sheet and Doc controls (parts.rs)
    parts: HashMap<ControlId, parts::Part>,
    /// The keyboard focus of each Checkbox, Switch and Radio (form.rs)
    toggles: HashMap<ControlId, FocusHandle>,
    /// The Dropdown whose menu is open
    drop_open: Option<dropdown::DropOpen>,
    /// The option the keyboard stopped on when the menu closed without a choice
    /// (Escape or a click elsewhere): the field keeps showing it and Enter then
    /// chooses it
    drop_kept: Option<(ControlId, usize)>,
    /// Whether the keyboard is in the field's text (after the menu was opened or closed)
    /// and not on the arrow button: Tab then goes to the button first
    drop_text_focus: bool,
    /// Set when Enter chose an option: the click gpui sends when Enter is released
    /// must not open the menu again
    drop_skip_click: bool,
    /// The scroll position of each Dropdown's menu
    drop_scroll: std::cell::RefCell<HashMap<ControlId, gpui::ScrollHandle>>,
    /// Whether the keyboard (not the pointer) gave the focus to the control that has it:
    /// a Dropdown then shows it on its arrow
    focus_visible: bool,
    /// What has the keyboard when no control does, so that Tab reaches the window's own key handler
    root_focus: FocusHandle,
    /// The DatePicker that is open (date_picker.rs), and whether the window's own
    /// handler is to take the keyboard for it when it is next drawn
    date_picker: Option<date_picker::Dp>,
    dialog_focus_pending: bool,
    /// The parsed text of each Markdown control (markdown.rs)
    md_cache: markdown::Cache,
    /// The fonts the page registered: Flet's name and the name gpui knows
    /// the font by (canvas.rs), and the file each was read from
    font_names: canvas::FontNames,
    font_loaded: HashMap<String, String>,
    /// The pictures of Canvas shapes, decoded
    pictures: canvas::Pictures,
    /// Where each GestureDetector was last drawn (stack.rs)
    origins: std::cell::RefCell<HashMap<ControlId, std::rc::Rc<std::cell::Cell<gpui::Point<gpui::Pixels>>>>>,
    /// Whether Shift was last reported to a KeyboardListener as down
    shift_sent: std::cell::Cell<bool>,
    /// The last bytes that arrived on each data channel
    data_in: HashMap<u32, Vec<u8>>,
    /// The id of the next data channel (unique over the connection)
    next_channel: u32,
    /// Where the focused TextField's caret was drawn in the window, written
    /// while it is painted: the IME's candidate window is placed there
    caret: std::rc::Rc<std::cell::Cell<Option<Bounds<gpui::Pixels>>>>,
    /// The caret position the platform was last told about
    caret_told: std::cell::Cell<Option<Bounds<gpui::Pixels>>>,
}

impl FletView {
    fn new(dark: bool, root_focus: FocusHandle) -> FletView {
        FletView {
            tree: Tree::new(),
            sender: None,
            status: "つないでいます".into(),
            title: "Flet".into(),
            fields: HashMap::new(),
            focused: None,
            scratch: Editor::new(""),
            reported: None,
            dark,
            reported_dark: dark,
            pending_focus: None,
            icon_theme: std::cell::Cell::new(None),
            lists: std::cell::RefCell::new(HashMap::new()),
            parts: HashMap::new(),
            toggles: HashMap::new(),
            drop_open: None,
            drop_skip_click: false,
            drop_kept: None,
            drop_text_focus: false,
            drop_scroll: std::cell::RefCell::new(HashMap::new()),
            focus_visible: false,
            root_focus,
            date_picker: None,
            dialog_focus_pending: false,
            md_cache: Default::default(),
            font_names: Default::default(),
            font_loaded: HashMap::new(),
            pictures: Default::default(),
            origins: Default::default(),
            shift_sent: std::cell::Cell::new(false),
            data_in: HashMap::new(),
            next_channel: 1,
            caret: Default::default(),
            caret_told: Default::default(),
        }
    }

    /// The colours in use: the Page's `theme_mode`, and with "system" or
    /// none the system's brightness (`page.dart`)
    fn scheme(&self) -> &'static Scheme {
        let mode = self.tree.root.and_then(|r| self.tree.get(r)).and_then(|p| p.get_str("theme_mode"));
        let dark = match mode {
            Some("dark") => true,
            Some("light") => false,
            _ => self.dark,
        };
        if dark {
            &DARK
        } else {
            &LIGHT
        }
    }

    /// The background behind the controls: the Page's `bgcolor`, or surface
    fn page_bg(&self) -> gpui::Rgba {
        let k = self.scheme();
        let page = self.tree.root.and_then(|r| self.tree.get(r));
        page.and_then(|p| p.get_str("bgcolor")).and_then(|s| color(s, k)).unwrap_or(gpui::rgb(k.surface))
    }

    /// The system's brightness, written to the Page when it changes, with
    /// `platform_brightness_change` (`flet_backend.dart`)
    fn report_brightness(&mut self, window: &Window) {
        self.dark = is_dark(window.appearance());
        if self.reported_dark == self.dark {
            return;
        }
        let Some(root) = self.tree.root else { return };
        self.reported_dark = self.dark;
        let name = if self.dark { "dark" } else { "light" };
        let props = Value::map(vec![("platform_brightness", Value::str(name))]);
        let _ = self.tree.update(root, &props);
        if let Some(s) = &self.sender {
            let _ = s.update_props(root, props);
            if self.tree.get(root).is_some_and(|c| c.has_event("platform_brightness_change")) {
                let _ = s.send_event(root, "platform_brightness_change", Value::str(name));
            }
        }
    }

    fn take(&mut self, ev: Event, cx: &mut Context<Self>) {
        match ev {
            Event::Registered(r, sender) => {
                match self.tree.set_root(&r.page_patch) {
                    Ok(_) => self.status = ui::tf!("flet_registered", r.session_id.unwrap_or_default()),
                    Err(e) => self.status = ui::tf!("flet_page_unreadable", e),
                }
                self.sender = Some(sender);
            }
            Event::In(incoming) => match apply(&mut self.tree, &incoming) {
                Ok(Some(changed)) => self.status = ui::tf!("flet_diff_applied", changed.len()),
                Ok(None) => match &incoming {
                    Incoming::Crashed(m) => self.status = ui::tf!("flet_python_crashed", m),
                    Incoming::Invoke(req) => {
                        // The Sheet and the Doc answer their own methods; for any
                        // other control say so rather than let Python wait
                        if !self.invoke_part(req, cx) && !self.invoke_field(req, cx) && !self.invoke_scroll(req, cx) && !self.invoke_picker(req) {
                            if let Some(s) = &self.sender {
                                let _ = s.invoke_result(req, Value::Nil, Some(format!("{} は未対応です", req.name)));
                            }
                        }
                    }
                    Incoming::Data { channel, bytes } => {
                        self.data_in.insert(*channel, bytes.clone());
                    }
                    _ => {}
                },
                Err(e) => self.status = ui::tf!("flet_diff_cant_apply", e),
            },
            Event::Ended(why) => {
                self.status = why;
                self.close_parts(cx);
                // Flet's own client closes with the program; so does this window
                quit_later(cx);
            }
        }
        if let Some(t) = self.tree.root.and_then(|r| self.tree.get(r)).and_then(|p| p.get_str("title")) {
            self.title = t.to_string();
        }
        self.sync_fonts(cx);
        self.sync_toggles(cx);
        self.sync_fields(cx);
        self.sync_parts(cx);
        self.sync_dialogs();
        cx.notify();
    }

    /// Moves the keyboard to a field, or away from all of them (`None`): the
    /// field that loses it gets `blur`, the one that gains it `focus`
    /// (`textfield.dart`, `_onFocusChange`)
    fn set_focus(&mut self, to: Option<ControlId>, window: &mut Window, cx: &mut Context<Self>) {
        if self.focused == to {
            return;
        }
        // The menu of a Dropdown closes when the keyboard goes elsewhere
        if self.drop_open.is_some_and(|o| Some(o.id) != to) {
            self.close_dropdown();
        }
        self.drop_text_focus = false;
        if self.drop_kept.is_some_and(|k| Some(k.0) != to) {
            self.drop_kept = None;
        }
        if let Some(old) = self.focused.take() {
            self.event(old, "blur", Value::Nil);
        }
        let handle = to.and_then(|id| match self.fields.get(&id) {
            Some(f) => Some((id, f.focus.clone())),
            None => match self.toggles.get(&id) {
                Some(h) => Some((id, h.clone())),
                // A Sheet or a Doc keeps the keyboard in its own view
                None => self.part_focus(id, cx).map(|h| (id, h)),
            },
        });
        match handle {
            Some((id, handle)) => {
                window.focus(&handle, cx);
                self.focused = Some(id);
                self.event(id, "focus", Value::Nil);
            }
            None => window.focus(&self.root_focus, cx),
        }
        cx.notify();
    }

    fn event(&self, id: ControlId, name: &str, data: Value) {
        if let (Some(s), Some(c)) = (&self.sender, self.tree.get(id)) {
            if c.has_event(name) {
                let _ = s.send_event(id, name, data);
            }
        }
    }

    /// The window's size, written to the Page when it changes
    fn report_size(&mut self, window: &Window) {
        let s = window.viewport_size();
        let now = (f32::from(s.width), f32::from(s.height));
        if self.reported == Some(now) {
            return;
        }
        // Before the page is registered there is nothing to write it to; the
        // size is reported once the page exists
        let Some(root) = self.tree.root else { return };
        self.reported = Some(now);
        let props = Value::map(vec![("width", Value::F64(now.0 as f64)), ("height", Value::F64(now.1 as f64))]);
        let _ = self.tree.update(root, &props);
        if let Some(s) = &self.sender {
            let _ = s.update_props(root, props.clone());
            if self.tree.get(root).is_some_and(|c| c.has_event("resize")) {
                let _ = s.send_event(root, "resize", props);
            }
        }
    }

    // ---- drawing ----------------------------------------------------------

    /// Draws a control. `parent` is the axis of the Column or Row it sits in
    /// (None when the parent is bounded both ways, like a View): there
    /// `expand` means something, and the other axis is bounded.
    fn element(&self, id: ControlId, parent: Parent, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = self.tree.get(id) else { return div().into_any_element() };
        let el: AnyElement = match c.ctype.as_str() {
            "View" => self.view(c, cx),
            "Column" => self.column(c, true, cx),
            "Row" => self.column(c, false, cx),
            "ListView" => self.list_view(c, cx),
            "Text" => self.text(c),
            "Button" => self.button(c, cx),
            "TextField" => self.text_field(c, cx),
            "Icon" => self.icon(c, cx),
            "Divider" => self.divider(c),
            "VerticalDivider" => self.vertical_divider(c),
            "ListTile" => self.list_tile(c, cx),
            "Dropdown" => self.dropdown(c, cx),
            "Markdown" => self.markdown(c, cx),
            "DataTable" => self.data_table(c, cx),
            "Container" => self.container(c, parent, cx),
            "Card" => self.card(c, parent, cx),
            "Checkbox" => self.checkbox(c, cx),
            "Switch" => self.switch(c, cx),
            "Radio" => self.radio(c, cx),
            "RadioGroup" => self.radio_group(c, parent, cx),
            "OfficeworkSheet" | "OfficeworkDoc" => self.part_element(c, parent, cx),
            "Stack" => self.stack(c, cx),
            "Canvas" => self.canvas(c, parent, cx),
            "GestureDetector" => self.gesture(c, parent, cx),
            "KeyboardListener" => self.key_listener(c, parent, cx),
            other => div()
                .px_2()
                .py_1()
                .border_1()
                .border_dashed()
                .border_color(gpui::rgb(0xC0C0C0))
                .text_color(gpui::rgb(0x888888))
                .child(format!("{other}(未対応)"))
                .into_any_element(),
        };
        self.layout(div().child(el), c, parent).into_any_element()
    }

    /// Whether a control takes all the width it is offered: a View (the
    /// page fills the window), a Row (unless tight), an expanding TextField, and a
    /// Column holding one of those (Flutter sizes a Column to its widest child)
    fn wants_full_width(&self, c: &Control) -> bool {
        let tight = c.get_bool("tight").unwrap_or(false);
        match c.ctype.as_str() {
            "View" | "ListView" | "Divider" | "ListTile" => true,
            "DataTable" => self.table_flex_column(c).is_some() && self.table_width_bounded(c),
            "Markdown" => self.markdown_wants_full(c),
            "Container" | "Card" => self.box_wants_full(c, true),
            "RadioGroup" => self.tree.child(c.id, "content").and_then(|k| self.tree.get(k)).is_some_and(|k| self.wants_full_width(k)),
            "Checkbox" | "Radio" => self.toggle_fills_width(c),
            // A Sheet or a Doc with a `width` is that wide, not the room offered
            "OfficeworkSheet" | "OfficeworkDoc" => c.get_f64("width").is_none(),
            "Row" => !tight,
            // A Canvas with an infinite width (`expand`) fills the room
            "Canvas" => c.get_f64("width").is_some_and(|w| !w.is_finite()),
            "GestureDetector" | "KeyboardListener" => self.tree.child(c.id, "content").and_then(|k| self.tree.get(k)).is_some_and(|k| self.wants_full_width(k)),
            // 300 wide unless it expands (`textfield.dart`)
            "TextField" => expand_of(c).is_some(),
            "Column" => self.tree.children(c.id, "controls").iter().any(|k| self.tree.get(*k).is_some_and(|k| self.wants_full_width(k))),
            _ => false,
        }
    }

    /// Whether a control takes all the height it is offered: a View, a
    /// Column (unless tight), and a Row holding one
    fn wants_full_height(&self, c: &Control) -> bool {
        let tight = c.get_bool("tight").unwrap_or(false);
        match c.ctype.as_str() {
            "View" | "ListView" => true,
            // As high as the Row it is in, when that Row has a height
            "VerticalDivider" => self.row_height_bounded(c),
            "Container" | "Card" => self.box_wants_full(c, false),
            "RadioGroup" => self.tree.child(c.id, "content").and_then(|k| self.tree.get(k)).is_some_and(|k| self.wants_full_height(k)),
            // The same for `height`: a Row of Sheets 200 high is 200 high
            "OfficeworkSheet" | "OfficeworkDoc" => c.get_f64("height").is_none(),
            "Column" => !tight,
            "Canvas" => c.get_f64("height").is_some_and(|h| !h.is_finite()),
            "GestureDetector" | "KeyboardListener" => self.tree.child(c.id, "content").and_then(|k| self.tree.get(k)).is_some_and(|k| self.wants_full_height(k)),
            "Row" => self.tree.children(c.id, "controls").iter().any(|k| self.tree.get(*k).is_some_and(|k| self.wants_full_height(k))),
            _ => false,
        }
    }

    /// The properties every control has (`LayoutControl`): size, expand,
    /// opacity, visibility, and Flutter's sizing: a control takes the room
    /// it is offered on an axis only when that room is bounded
    fn layout(&self, mut d: gpui::Div, c: &Control, parent: Parent) -> gpui::Div {
        d = d.flex().flex_col();
        // The margin is room around the control: padding of the wrapper, which
        // also widens an explicit size by it (a Card has 4 unless it says so)
        let m = match c.get("margin") {
            Some(p) => edge_insets(p),
            None if c.ctype == "Card" => [4.0; 4],
            None => [0.0; 4],
        };
        if m != [0.0; 4] {
            d = d.pt(px(m[0])).pr(px(m[1])).pb(px(m[2])).pl(px(m[3]));
        }
        if parent.bounds_width() && self.wants_full_width(c) {
            d = d.w_full();
        }
        // A table is as wide as its columns are, even where that is more than it is offered
        if c.ctype == "DataTable" {
            d = d.flex_shrink_0();
        }
        if parent.bounds_height() && self.wants_full_height(c) {
            d = d.h_full();
        }
        if let Some(w) = c.get_f64("width").filter(|w| w.is_finite()) {
            d = d.w(px(w as f32 + m[1] + m[3])).flex_shrink_0();
        }
        if let Some(h) = c.get_f64("height").filter(|h| h.is_finite()) {
            d = d.h(px(h as f32 + m[0] + m[2])).flex_shrink_0();
        }
        if parent.expand_axis().is_some() {
            if let Some(n) = expand_of(c) {
                d = d.flex_basis(px(0.0)).flex_grow(n as f32).min_h_0().min_w_0();
            }
        }
        if let Some(o) = c.get_f64("opacity") {
            d = d.opacity(o as f32);
        }
        // `disabled` is inherited. A Button looks disabled by being dimmed (an
        // approximation of Material's disabled colours); the other controls draw their
        // own disabled look (TextField, Checkbox, Switch, Radio) or have none (a Column,
        // a Container, a Text), and they are not dimmed
        if c.ctype == "Button" && self.is_disabled(c) {
            d = d.opacity(0.5);
        }
        d
    }

    fn children(&self, id: ControlId, prop: &str, parent: Parent, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.tree.children(id, prop).into_iter().map(|cid| self.element(cid, parent, cx)).collect()
    }

    /// A View: the page's root column, padded (10 by default)
    fn view(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let pad = c.get("padding").map(edge_insets).unwrap_or([10.0; 4]);
        let spacing = c.get_f64("spacing").unwrap_or(10.0) as f32;
        let mut d = div()
            .id(name("view", c.id))
            .flex()
            .flex_col()
            .size_full()
            .pt(px(pad[0]))
            .pr(px(pad[1]))
            .pb(px(pad[2]))
            .pl(px(pad[3]))
            .gap(px(spacing));
        // A View scrolls only when told to (Flet's `scroll`); a scroll box
        // would give its children unbounded height and `expand` nothing to fill
        let scrolls = is_scrollable(c);
        if scrolls {
            let handle = self.scroll_state(c, false, &self.tree.children(c.id, "controls"));
            d = d.overflow_y_scroll().track_scroll(&handle);
        }
        d = main_axis(d, c.get_str("vertical_alignment"));
        d = cross_axis(d, c.get_str("horizontal_alignment"));
        if let Some(bg) = c.get_str("bgcolor").and_then(|s| color(s, self.scheme())) {
            d = d.bg(bg);
        }
        let d = d.children(self.children(c.id, "controls", Parent::View, cx));
        if scrolls {
            self.scroll_wrap(c, false, d, cx)
        } else {
            d.into_any_element()
        }
    }

    /// Column (`vertical`) and Row: a flex box with Flet's spacing and
    /// alignments (`column.dart`, `row.dart`)
    fn column(&self, c: &Control, vertical: bool, cx: &mut Context<Self>) -> AnyElement {
        let spacing = c.get_f64("spacing").unwrap_or(10.0) as f32;
        let tight = c.get_bool("tight").unwrap_or(false);
        let mut d = div().id(name("box", c.id)).flex().gap(px(spacing));
        d = if vertical { d.flex_col() } else { d.flex_row() };
        // mainAxisSize.max: fill the wrapper (`layout` decides how much of
        // the parent's room the wrapper gets)
        if !tight {
            d = d.size_full();
        }
        d = main_axis(d, c.get_str("alignment"));
        let cross = if vertical { c.get_str("horizontal_alignment") } else { c.get_str("vertical_alignment").or(Some("center")) };
        d = cross_axis(d, cross);
        let scrolls = is_scrollable(c);
        if scrolls {
            let handle = self.scroll_state(c, !vertical, &self.tree.children(c.id, "controls"));
            d = if vertical { d.overflow_y_scroll() } else { d.overflow_x_scroll() }.track_scroll(&handle);
        }
        let axis = if vertical { Parent::Column } else { Parent::Row };
        let d = d.children(self.children(c.id, "controls", axis, cx));
        if scrolls {
            self.scroll_wrap(c, !vertical, d, cx)
        } else {
            d.into_any_element()
        }
    }

    /// ListView (`list_view.dart`): a scrolling list. The items follow one
    /// another (`spacing` 0 by default) and stretch across it; with
    /// `divider_thickness` the spacing holds a Divider in outline-variant.
    /// Where the parent leaves its length unbounded it takes the length of
    /// its items (`shrinkWrap`); otherwise it takes the room it gets and
    /// scrolls. `auto_scroll` keeps it at its end whenever its items change
    /// (`scrollable_control.dart`; the jump is immediate, not animated).
    fn list_view(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let horizontal = c.get_bool("horizontal").unwrap_or(false);
        let spacing = c.get_f64("spacing").unwrap_or(0.0) as f32;
        let thickness = c.get_f64("divider_thickness").unwrap_or(0.0) as f32;
        let pad = c.get("padding").map(edge_insets).unwrap_or([0.0; 4]);
        let items = self.tree.children(c.id, "controls");
        let handle = self.scroll_state(c, horizontal, &items);
        let mut d = div().id(name("list", c.id)).flex().size_full().track_scroll(&handle);
        d = match (horizontal, c.get_bool("reverse") == Some(true)) {
            (false, false) => d.flex_col().overflow_y_scroll(),
            (false, true) => d.flex_col_reverse().overflow_y_scroll(),
            (true, false) => d.flex_row().overflow_x_scroll(),
            (true, true) => d.flex_row_reverse().overflow_x_scroll(),
        };
        d = d.items_stretch().pt(px(pad[0])).pr(px(pad[1])).pb(px(pad[2])).pl(px(pad[3]));
        let axis = if horizontal { Parent::Row } else { Parent::Column };
        let extent = c.get_f64("item_extent").filter(|_| spacing <= 0.0).map(|e| e as f32);
        let line = gpui::rgb(self.scheme().outline_variant);
        for (i, id) in items.iter().enumerate() {
            if i > 0 && spacing > 0.0 {
                // Divider / VerticalDivider: a line of `thickness` in the
                // middle of the gap
                let mut gap = div().flex().flex_shrink_0().items_center().justify_center();
                gap = if horizontal { gap.w(px(spacing)).flex_col() } else { gap.h(px(spacing)).flex_row() };
                if thickness > 0.0 {
                    let rule = div().bg(line);
                    gap = gap.child(if horizontal { rule.w(px(thickness)).h_full() } else { rule.h(px(thickness)).w_full() });
                }
                d = d.child(gap);
            }
            // An item keeps its length: the list scrolls rather than squeezes
            // (in a horizontal list the item is stretched to the list's height)
            let slot = div().flex().flex_shrink_0();
            let slot = if horizontal { slot.flex_row() } else { slot.flex_col() };
            // `item_extent` fixes the length of every item, unless the items are spaced
            let slot = match extent {
                Some(e) if horizontal => slot.w(px(e)),
                Some(e) => slot.h(px(e)),
                None => slot,
            };
            d = d.child(slot.child(self.element(*id, axis, cx)));
        }
        self.scroll_wrap(c, horizontal, d, cx)
    }

    /// Text (`text.dart`): value, size, weight, italic, colours, alignment
    fn text(&self, c: &Control) -> AnyElement {
        let value = c.get_str("value").unwrap_or("").to_string();
        let size = c.get_f64("size").map(|s| s as f32);
        // A wrapped Text keeps one height for all its lines
        let mixed = mixed_line_height(&value, size.unwrap_or(TEXT_PX));
        let k = self.scheme();
        let w = c.get_str("weight").map(weight);
        let italic = c.get_bool("italic") == Some(true);
        let own = c.get_str("color").and_then(|s| color(s, k));
        // A bold Text is drawn in runs, which need the colour spelled out;
        // inside a Button the label's colour is the Text's
        let ink = own.unwrap_or_else(|| match self.icon_theme.get() {
            Some((_, ink)) => ink,
            None => gpui::rgb(k.on_surface),
        });
        let runs = w.filter(|w| w.0 >= FontWeight::SEMIBOLD.0).and_then(|w| font_runs(&value, w, italic, ink.into()));
        let mut d = div();
        d = match runs {
            Some(runs) => d.child(gpui::StyledText::new(SharedString::from(value)).with_runs(runs)),
            None => d.child(SharedString::from(value)),
        };
        if let Some(s) = size {
            d = d.text_size(px(s));
        }
        if let Some(h) = mixed {
            d = d.line_height(px(h));
        }
        if let Some(w) = w {
            d = weighted(d, w);
        }
        if italic {
            d = d.italic();
        }
        if let Some(col) = own {
            d = d.text_color(col);
        }
        if let Some(bg) = c.get_str("bgcolor").and_then(|s| color(s, k)) {
            d = d.bg(bg);
        }
        d = match c.get_str("text_align") {
            Some("center") => d.text_center(),
            Some("right") | Some("end") => d.text_right(),
            _ => d,
        };
        if c.get_bool("no_wrap") == Some(true) {
            d = d.whitespace_nowrap();
        }
        d.into_any_element()
    }

    /// Button (`button.dart`): Flutter's ElevatedButton in Material 3 at the
    /// desktop's compact density: 32 high, 24 either side, a stadium in
    /// surface-container-low with the level-1 shadow, the label in primary
    /// (labelLarge: 14, medium). Hovering lays primary over it at 8%.
    /// `click` goes to Python.
    fn button(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let disabled = c.get_bool("disabled") == Some(true);
        // With a style the Dart client's own default background (surface)
        // replaces Material's
        let styled = c.get("_internals").and_then(|i| i.get("style")).is_some();
        let bg_default = if styled { k.surface } else { k.surface_container_low };
        let bg = style_color(c, "bgcolor").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(bg_default));
        let fg = style_color(c, "color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(k.primary));
        let mut d = div()
            .id(name("btn", id))
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap_2()
            // 32 is a minimum (compact density): a parent that gives the button
            // a tight height, such as a horizontal ListView, makes it taller
            .min_h(px(32.0))
            .flex_grow(1.0)
            .px(px(24.0))
            .rounded_full()
            .bg(bg)
            .shadow(boxes::elevation_shadows(1.0, gpui::rgb(0x000000)))
            .text_color(fg)
            .text_size(px(14.0))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .cursor_pointer();
        if !disabled {
            let hover = mix(bg, gpui::rgb(k.primary), 0.08);
            d = d.hover(move |s| s.bg(hover)).on_click(cx.listener(move |this, _ev, _window, cx| {
                // A Container with `on_click` around the button does not get this press
                cx.stop_propagation();
                this.event(id, "click", Value::Nil);
            }));
        }
        // Inside the button an Icon is 18 and takes the label's colour
        // (ButtonStyleButton's IconTheme)
        let outer = self.icon_theme.replace(Some((18.0, fg)));
        let content: Option<AnyElement> = match c.get("content") {
            Some(fletview::Prop::Control(cid)) => Some(self.element(*cid, Parent::Bounded, cx)),
            _ => c.get_str("content").map(|t| div().child(SharedString::from(t.to_string())).into_any_element()),
        };
        let icon = self.icon_of(c, "icon", cx);
        self.icon_theme.set(outer);
        match (icon, content) {
            // ElevatedButton.icon: 16 before the icon, 24 after the label
            (Some(icon), Some(content)) => d.pl(px(16.0)).child(icon).child(content).into_any_element(),
            (None, Some(content)) => d.child(content).into_any_element(),
            // The Dart client refuses an icon without content
            (_, None) => error_box("Button", "\"icon\" must be specified together with \"content\""),
        }
    }

    /// Icon (`icon.dart`): a glyph of Flutter's Material Icons font, `size`
    /// square (24, or the button's 18), in `color` (black at 87% on light,
    /// white on dark, or the button's label colour)
    fn icon(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        self.icon_of(c, "icon", cx).unwrap_or_else(|| div().into_any_element())
    }

    /// The icon in property `prop`: an icon number, or a control drawn as it is
    /// (`buildIconOrWidget`). For an Icon control, its own size and colour apply.
    fn icon_of(&self, c: &Control, prop: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(fletview::Prop::Control(cid)) = c.get(prop) {
            return Some(self.element(*cid, Parent::Bounded, cx));
        }
        let ch = c.get_value(prop).and_then(Value::as_i64).and_then(fletview::icon_char)?;
        let k = self.scheme();
        let (size, ink) = match self.icon_theme.get() {
            Some(t) => t,
            None => (24.0, if std::ptr::eq(k, &DARK) { gpui::rgb(0xFFFFFF) } else { gpui::rgba(0x000000DD) }),
        };
        // An Icon control's own size and colour; a Button's `icon` has none
        let own = c.ctype == "Icon";
        let size = if own { c.get_f64("size").map(|s| s as f32).unwrap_or(size) } else { size };
        let ink = if own { c.get_str("color").and_then(|s| color(s, k)).unwrap_or(ink) } else { ink };
        Some(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .size(px(size))
                .font_family(fletview::MATERIAL_ICONS_FAMILY)
                .text_size(px(size))
                .line_height(px(size))
                .font_weight(FontWeight::NORMAL)
                .text_color(ink)
                .child(SharedString::from(ch.to_string()))
                .into_any_element(),
        )
    }

    /// The focus handle of the TextField that has the keyboard (the IME is
    /// given to it); a Sheet or a Doc takes its own input
    fn focused_handle(&self) -> Option<FocusHandle> {
        self.focused.and_then(|id| self.fields.get(&id)).map(|f| f.focus.clone())
    }
}

fn name(kind: &str, id: ControlId) -> SharedString {
    format!("flet-{kind}-{id}").into()
}

/// Whether a Column, Row or View scrolls: it has a `scroll` (a mode or a `Scrollbar`)
fn is_scrollable(c: &Control) -> bool {
    match c.get("scroll") {
        Some(fletview::Prop::Value(v)) => !v.is_nil(),
        Some(_) => true,
        None => false,
    }
}

/// Flet's `MainAxisAlignment` names
fn main_axis(d: gpui::Stateful<gpui::Div>, a: Option<&str>) -> gpui::Stateful<gpui::Div> {
    match a {
        Some("center") => d.justify_center(),
        Some("end") => d.justify_end(),
        Some("space_between") | Some("spaceBetween") => d.justify_between(),
        Some("space_around") | Some("spaceAround") => d.justify_around(),
        Some("space_evenly") | Some("spaceEvenly") => d.justify_evenly(),
        _ => d.justify_start(),
    }
}

/// Flet's `CrossAxisAlignment` names
fn cross_axis(d: gpui::Stateful<gpui::Div>, a: Option<&str>) -> gpui::Stateful<gpui::Div> {
    match a {
        Some("center") => d.items_center(),
        Some("end") => d.items_end(),
        Some("stretch") => d.items_stretch(),
        Some("baseline") => d.items_baseline(),
        _ => d.items_start(),
    }
}

/// `{"left", "top", "right", "bottom"}` or one number → top, right, bottom, left
fn edge_insets(p: &fletview::Prop) -> [f32; 4] {
    if let Some(n) = p.as_value().and_then(Value::as_f64) {
        return [n as f32; 4];
    }
    let g = |k: &str| p.get(k).and_then(fletview::Prop::as_value).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    [g("top"), g("right"), g("bottom"), g("left")]
}

fn weight(w: &str) -> FontWeight {
    match w.to_ascii_lowercase().as_str() {
        "bold" | "w700" => FontWeight::BOLD,
        "w100" => FontWeight::THIN,
        "w200" => FontWeight::EXTRA_LIGHT,
        "w300" => FontWeight::LIGHT,
        "w500" => FontWeight::MEDIUM,
        "w600" => FontWeight::SEMIBOLD,
        "w800" => FontWeight::EXTRA_BOLD,
        "w900" => FontWeight::BLACK,
        _ => FontWeight::NORMAL,
    }
}

/// What the Dart client shows for a control it cannot draw (`ErrorControl`):
/// "Error displaying <type>" and why, white on red
fn error_box(ctype: &str, why: &str) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .rounded(px(4.0))
        .bg(gpui::rgb(0xF44336))
        .text_color(gpui::rgb(0xFFFFFF))
        .child(div().font_weight(FontWeight::MEDIUM).child(SharedString::from(format!("Error displaying {ctype}"))))
        .child(div().text_size(px(12.0)).opacity(0.85).child(SharedString::from(why.to_string())))
        .into_any_element()
}

/// A button's colour. Python's Button moves its `color` and `bgcolor` into
/// `_internals.style` (`button.py`, `before_update`); a style gives one
/// colour or one per state, and then the "default" one is used.
fn style_color<'a>(c: &'a Control, name: &str) -> Option<&'a str> {
    let p = c.get("_internals")?.get("style")?.get(name)?;
    match p {
        fletview::Prop::Value(v) => v.as_str(),
        fletview::Prop::Map(_) => p.get("default")?.as_value()?.as_str(),
        _ => None,
    }
}

/// Whether the system's appearance is dark
fn is_dark(a: gpui::WindowAppearance) -> bool {
    matches!(a, gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark)
}

/// A control's `expand` as a flex factor: true is 1, a positive number is
/// itself, anything else is none
fn expand_of(c: &Control) -> Option<f64> {
    match c.get_value("expand") {
        Some(Value::Bool(true)) => Some(1.0),
        Some(v) => v.as_f64().filter(|n| *n > 0.0),
        None => None,
    }
}

/// `b` laid over `a` at `t` (Material's state layers)
fn mix(a: gpui::Rgba, b: gpui::Rgba, t: f32) -> gpui::Rgba {
    gpui::Rgba { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a }
}

/// `c` with its alpha replaced by `a` (Flutter's `withOpacity` on an opaque colour)
fn alpha(c: gpui::Rgba, a: f32) -> gpui::Rgba {
    gpui::Rgba { a, ..c }
}

/// A Flet colour: `#RRGGBB`, `#AARRGGBB`, one of Material's names, or a
/// colour role of the theme in use (`ft.Colors.PRIMARY` is "primary")
fn color(s: &str, k: &Scheme) -> Option<gpui::Rgba> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        return match hex.len() {
            6 => u32::from_str_radix(hex, 16).ok().map(gpui::rgb),
            8 => u32::from_str_radix(hex, 16).ok().map(|argb| gpui::rgba((argb << 8) | (argb >> 24))),
            _ => None,
        };
    }
    let (name, alpha) = match s.split_once(',') {
        Some((n, a)) => (n.trim(), a.trim().parse::<f32>().ok()),
        None => (s, None),
    };
    let key = name.to_ascii_lowercase().replace('_', "");
    let rgb = match key.as_str() {
        "red" => 0xF44336,
        "pink" => 0xE91E63,
        "purple" => 0x9C27B0,
        "blue" => 0x2196F3,
        "lightblue" => 0x03A9F4,
        "cyan" => 0x00BCD4,
        "teal" => 0x009688,
        "green" => 0x4CAF50,
        "lightgreen" => 0x8BC34A,
        "lime" => 0xCDDC39,
        "yellow" => 0xFFEB3B,
        "amber" => 0xFFC107,
        "orange" => 0xFF9800,
        "deeporange" => 0xFF5722,
        "brown" => 0x795548,
        "grey" | "gray" => 0x9E9E9E,
        "bluegrey" => 0x607D8B,
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        "primary" => k.primary,
        "onprimary" => k.on_primary,
        "primarycontainer" => k.primary_container,
        "onprimarycontainer" => k.on_primary_container,
        "secondary" => k.secondary,
        "onsecondary" => k.on_secondary,
        "secondarycontainer" => k.secondary_container,
        "onsecondarycontainer" => k.on_secondary_container,
        "tertiary" => k.tertiary,
        "ontertiary" => k.on_tertiary,
        "error" => k.error,
        "onerror" => k.on_error,
        "errorcontainer" => k.error_container,
        "surface" => k.surface,
        "onsurface" => k.on_surface,
        "onsurfacevariant" => k.on_surface_variant,
        "surfacecontainerlowest" => k.surface_container_lowest,
        "surfacecontainerlow" => k.surface_container_low,
        "surfacecontainer" => k.surface_container,
        "surfacecontainerhigh" => k.surface_container_high,
        "surfacecontainerhighest" => k.surface_container_highest,
        "outline" => k.outline,
        "outlinevariant" => k.outline_variant,
        "inversesurface" => k.inverse_surface,
        "oninversesurface" => k.on_inverse_surface,
        "shadow" | "scrim" => 0x000000,
        "transparent" => return Some(gpui::rgba(0x00000000)),
        // A shade of a swatch: "pink100", "redaccent200"
        other => match palette::SHADES.binary_search_by_key(&other, |e| e.0) {
            Ok(i) => palette::SHADES[i].1,
            Err(_) => return None,
        },
    };
    Some(match alpha {
        Some(a) => gpui::rgba((rgb << 8) | ((a.clamp(0.0, 1.0) * 255.0) as u32)),
        None => gpui::rgb(rgb),
    })
}

impl HasEditor for FletView {
    fn editor(&mut self) -> &mut Editor {
        match self.focused.and_then(|id| self.fields.get_mut(&id)) {
            Some(f) => &mut f.ed,
            None => &mut self.scratch,
        }
    }

    fn editor_ref(&self) -> &Editor {
        match self.focused.and_then(|id| self.fields.get(&id)) {
            Some(f) => &f.ed,
            None => &self.scratch,
        }
    }
}

impl EntityInputHandler for FletView {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<String> {
        handler::text_for_range(self, r, actual)
    }

    fn selected_text_range(&mut self, _i: bool, _w: &mut Window, _cx: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: handler::selected_range_utf16(self), reversed: false })
    }

    fn marked_text_range(&self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        handler::marked_range_utf16(self)
    }

    fn unmark_text(&mut self, _w: &mut Window, _cx: &mut Context<Self>) {
        handler::unmark(self)
    }

    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _w: &mut Window, cx: &mut Context<Self>) {
        let read_only = self.focused.and_then(|id| self.tree.get(id)).is_some_and(|c| c.get_bool("read_only") == Some(true));
        if self.focused.is_none() || read_only {
            return;
        }
        self.field_insert(r, text, cx);
    }

    fn replace_and_mark_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, sel: Option<Range<usize>>, _w: &mut Window, cx: &mut Context<Self>) {
        if self.focused.is_none() {
            return;
        }
        handler::replace_and_mark(self, r, text, sel);
        self.flush(cx);
    }

    fn bounds_for_range(&mut self, _r: Range<usize>, bounds: Bounds<gpui::Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Bounds<gpui::Pixels>> {
        // The IME puts its candidate window at the caret of the focused field
        Some(self.caret.get().unwrap_or(bounds))
    }

    fn character_index_for_point(&mut self, _p: gpui::Point<gpui::Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        None
    }
}

/// An element over the whole window that hands the focused field's keyboard
/// (and the IME) to the view, the way calc's grid does
struct Ime {
    view: Entity<FletView>,
}

impl IntoElement for Ime {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for Ime {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<gpui::ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (gpui::LayoutId, ()) {
        let mut s = gpui::Style { position: gpui::Position::Absolute, ..Default::default() };
        s.inset.top = px(0.0).into();
        s.inset.left = px(0.0).into();
        s.size.width = gpui::relative(1.0).into();
        s.size.height = gpui::relative(1.0).into();
        (window.request_layout(s, [], cx), ())
    }
    fn prepaint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: Bounds<gpui::Pixels>, _: &mut (), _: &mut Window, _: &mut App) {}
    fn paint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<gpui::Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let view = self.view.read(cx);
        if let Some(focus) = view.focused_handle() {
            // The platform learns the caret's place only when asked
            let at = view.caret.get();
            if view.caret_told.replace(at) != at {
                window.invalidate_character_coordinates();
            }
            window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);
        }
    }
}

impl Render for FletView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&self.title);
        // A dialog that was just opened takes the keyboard from the page
        if std::mem::take(&mut self.dialog_focus_pending) {
            window.focus(&self.root_focus, cx);
        }
        if let Some(id) = self.pending_focus.take() {
            cx.defer_in(window, move |this, window, cx| {
                this.set_focus(Some(id), window, cx);
                // A field given the keyboard by the program has all its text selected
                if let Some(f) = this.fields.get_mut(&id) {
                    f.ed.select_all();
                    f.anchor = 0;
                    f.visible.set(true);
                    this.report_selection(id);
                }
            });
        }
        // Painting writes it again for the focused field
        self.caret.set(None);
        self.report_size(window);
        self.report_brightness(window);
        let root = self.tree.root;
        let k = self.scheme();
        let mut d = div()
            .relative()
            .size_full()
            .track_focus(&self.root_focus)
            .bg(self.page_bg())
            .text_color(gpui::rgb(k.on_surface))
            .text_size(px(TEXT_PX))
            .when_some(page_font_cached(), |d, f| d.font(f))
            // Material 3's bodyMedium: the line is 1.43 times the font size,
            // for every size (Flet's Text keeps this multiplier when it sets `size`)
            .line_height(gpui::relative(TEXT_LINE))
            // A press outside every field takes the keyboard away, as Flutter
            // does on the desktop (`_EditableTextTapOutsideAction`)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    if let Some(f) = this.focused.filter(|f| this.fields.contains_key(f)) {
                        this.event(f, "tap_outside", Value::Nil);
                    }
                    this.set_focus(None, window, cx)
                }),
            )
            // Tab and Shift+Tab move the keyboard between the controls that take it
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                // An open dialog takes every key
                if this.dialog_key(ev, cx) {
                    cx.stop_propagation();
                    return;
                }
                let k = &ev.keystroke;
                if k.key == "tab" && !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform && this.focus_step(k.modifiers.shift, window, cx) {
                    cx.stop_propagation();
                }
            }));
        if let Some(r) = root {
            // The first view is the page being shown; routes come later
            if let Some(v) = self.tree.children(r, "views").into_iter().next() {
                d = d.child(self.element(v, Parent::Bounded, cx));
            } else {
                d = d.child(div().p_4().text_color(gpui::rgb(k.on_surface_variant)).child(self.status.clone()));
            }
        } else {
            d = d.child(div().p_4().text_color(gpui::rgb(k.on_surface_variant)).child(self.status.clone()));
        }
        // A dialog that is open is drawn over the page
        if let Some(layer) = self.date_picker_layer(cx) {
            d = d.child(layer);
        }
        d.child(Ime { view: cx.entity() })
    }
}

/// Reads from the socket on its own thread and queues what arrives
fn listen(url: String, queue: Queue, dark: bool) {
    std::thread::spawn(move || {
        let push = |e: Event| {
            if let Ok(mut q) = queue.lock() {
                q.push(e);
            }
        };
        let result = (|| -> std::io::Result<()> {
            let mut c = Client::connect(&url)?;
            let r = c.register(page_props(WIDTH as f64, HEIGHT as f64, platform(), if dark { "dark" } else { "light" }))?;
            push(Event::Registered(r, c.sender()));
            loop {
                push(Event::In(c.next()?));
            }
        })();
        push(Event::Ended(match result {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => "Python が終わりました".to_string(),
            Err(e) => format!("つながりが切れました: {e}"),
            Ok(()) => "終わりました".to_string(),
        }));
    });
}

/// Quits the application from a task that runs after the current event is
/// handled. The X11 client of gpui is borrowed while it calls the
/// should-close callback, and quitting needs it, so quitting inside the
/// callback panics with "RefCell already borrowed".
fn quit_later(cx: &mut App) {
    cx.spawn(async move |cx| {
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Starts as the client of the page and runs until the program ends
pub fn run(args: Args) {
    if let Err(e) = std::fs::write(&args.pid_file, std::process::id().to_string()) {
        eprintln!("pid ファイルに書けません({}): {e}", args.pid_file.display());
    }
    let queue: Queue = Arc::new(Mutex::new(Vec::new()));
    application().with_assets(ui::Icons).run(move |cx: &mut App| {
        ui::init_text_rendering(cx);
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(ops::font_data()), std::borrow::Cow::Borrowed(fletview::MATERIAL_ICONS_FONT)])
            .expect("フォント登録");
        // The Sheet and Doc controls are the application's own views: they need the
        // language and the key bindings the application sets up at its start
        ui::init_language();
        cx.bind_keys(ui::bindings_for("writer", "jo_doc"));
        cx.bind_keys(ui::bindings_for("calc", "jo_sheet"));
        let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
        let queue = queue.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions { title: Some("Flet".into()), ..Default::default() }),
                app_id: Some(face::profile::app_id()),
                ..Default::default()
            },
            move |window, cx| {
                // The page registers with the system's brightness; a later
                // change (the desktop portal answers after the window opens
                // on Linux) is written to the Page
                let dark = is_dark(window.appearance());
                listen(args.url.clone(), queue.clone(), dark);
                let view = cx.new(|cx: &mut Context<FletView>| {
                    cx.observe_window_appearance(window, |_this, _window, cx| cx.notify()).detach();
                    FletView::new(dark, cx.focus_handle())
                });
                // Every 30 ms, what the socket thread queued is applied on the
                // main thread (the same rule as calc's inlet)
                let v = view.clone();
                cx.spawn(async move |cx| {
                    loop {
                        cx.background_executor().timer(std::time::Duration::from_millis(30)).await;
                        let events: Vec<Event> = match queue.lock() {
                            Ok(mut q) => std::mem::take(&mut *q),
                            Err(_) => Vec::new(),
                        };
                        let _ = v.update(cx, |this, cx| {
                            for e in events {
                                this.take(e, cx);
                            }
                            // A Doc is reported a second after typing stops
                            this.tick_parts(cx);
                        });
                    }
                })
                .detach();
                window.on_window_should_close(cx, move |_, cx| {
                    quit_later(cx);
                    true
                });
                let root = view.read(cx).root_focus.clone();
                window.focus(&root, cx);
                view
            },
        )
        .expect("窓が開けません");
        cx.activate(true);
    });
}

#[cfg(all(test, target_os = "linux"))]
mod font_tests {
    use super::is_variable_font;

    /// A font file that is only a table directory with the given tags
    fn sfnt(tags: &[&[u8; 4]]) -> Vec<u8> {
        let mut v = vec![0, 1, 0, 0];
        v.extend((tags.len() as u16).to_be_bytes());
        v.extend([0u8; 6]);
        for t in tags {
            v.extend(t.iter());
            v.extend([0u8; 12]);
        }
        v
    }

    #[test]
    fn variable_font_has_an_fvar_table() {
        let dir = std::env::temp_dir().join(format!("flet-font-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (var, fixed) = (dir.join("var.otf"), dir.join("fixed.otf"));
        std::fs::write(&var, sfnt(&[b"cmap", b"fvar", b"head"])).unwrap();
        std::fs::write(&fixed, sfnt(&[b"cmap", b"head"])).unwrap();
        assert!(is_variable_font(&var, 0));
        assert!(!is_variable_font(&fixed, 0));
        assert!(!is_variable_font(&dir.join("missing.otf"), 0));
        std::fs::remove_dir_all(&dir).ok();
    }
}
