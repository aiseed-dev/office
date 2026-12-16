//! The model of Euro-Office's "Symbol" window (`SymbolTableDialog.js`), shared by writer and
//! calc: which codes the grid lists, the selection and the keys that move it, the recent and the
//! quick lists, and the 17 special characters. It draws nothing and reads no font: the host
//! passes the codes of the chosen font (`kumihan::font::codepoints`) to [`SymbolDlg::set_font`].
//! The drawing is `ui::symboldlg`.

use crate::unicode_blocks::BLOCKS;

/// Size of a grid cell (px, `SymbolTableDialog.js` CELL_WIDTH and CELL_HEIGHT)
pub const CELL_W: f32 = 31.0;
pub const CELL_H: f32 = 33.0;
/// The window: 448 × 420, and 38 more with the special characters tab
pub const WIDTH: f32 = 448.0;
pub const HEIGHT: f32 = 420.0;
pub const SPECIAL_EXTRA: f32 = 38.0;
/// The most recent symbols the window and the quick list keep
pub const MAX_RECENT: usize = 36;
pub const MAX_QUICK: usize = 25;
/// Two clicks on one cell within this time are a double-click
pub const DOUBLE_MS: u64 = 300;
/// Rows of the special list that show at the default size (301 px of 22 px rows)
pub const SPECIAL_ROWS: usize = 13;
/// Height of the grid box at the default size of the window (4 rows)
pub const GRID_H: f32 = 134.0;

/// Columns of the grid in a box of this width: `floor((w - 13) / 31)`, 13 at 416 px
pub fn cols(box_w: f32) -> usize {
    (((box_w - 13.0) / CELL_W).floor().max(1.0)) as usize
}

/// Rows of the grid in a box of this height: `floor((h - 2) / 33)`, 4 at the default size
pub fn rows(box_h: f32) -> usize {
    (((box_h - 2.0) / CELL_H).floor().max(1.0)) as usize
}

/// The height of the grid box for a window of this height (the grid takes what the window has
/// more than its default)
pub fn grid_height(window_h: f32, special: bool) -> f32 {
    GRID_H + (window_h - HEIGHT - if special { SPECIAL_EXTRA } else { 0.0 }).max(0.0)
}

/// A symbol and the font it is drawn and inserted in
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub code: u32,
    pub font: String,
}

/// Puts a symbol at the front: the same (code, font) appears once and the list is cut
pub fn push_recent(list: &mut Vec<Recent>, code: u32, font: &str, max: usize) {
    list.retain(|r| !(r.code == code && r.font == font));
    list.insert(0, Recent { code, font: font.to_string() });
    list.truncate(max);
}

/// `"8226 Arial;8364 Arial"`, the form kept in settings.toml
pub fn to_setting(list: &[Recent]) -> String {
    list.iter()
        .map(|r| format!("{} {}", r.code, r.font.chars().filter(|c| !matches!(c, '"' | '\\' | ';' | '\n' | '\r')).collect::<String>()))
        .collect::<Vec<_>>()
        .join(";")
}

pub fn from_setting(s: &str, max: usize) -> Vec<Recent> {
    s.split(';')
        .filter_map(|p| {
            let (c, f) = p.split_once(' ').unwrap_or((p, ""));
            let code: u32 = c.trim().parse().ok()?;
            char::from_u32(code)?;
            Some(Recent { code, font: f.trim().to_string() })
        })
        .take(max)
        .collect()
}

/// Which list: the dialog's own recent row or the ribbon's quick picker, of which editor
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Recent,
    Quick,
}

fn setting_key(kind: Kind, app: &str) -> String {
    match kind {
        Kind::Recent => format!("recent_symbols.{app}"),
        Kind::Quick => format!("quick_symbols.{app}"),
    }
}

/// Euro-Office's 25 quick symbols, all in Arial (`Toolbar.js` `specSymbols`)
pub const QUICK_DEFAULT: [u32; 25] = [
    0x2022, 0x20AC, 0xFF04, 0xA5, 0xA9, 0xAE, 0xBD, 0xBC, 0x2260, 0xB1, 0xF7, 0x221A, 0x2264, 0x2265, 0x2122, 0x221E, 0x7E,
    0xB0, 0xA7, 0x3B1, 0x3B2, 0x3C0, 0x394, 0x263A, 0x2665,
];

/// The business set the Japanese UI starts with (〒 ※ ㈱ ① …). It has no font of its own, so a
/// symbol inserted from it takes the font of the text.
pub const QUICK_BUSINESS: [u32; 25] = [
    0x3012, 0x203B, 0x3231, 0x3232, 0x2116, 0x3006, 0x2460, 0x2461, 0x2462, 0x2463, 0x2464, 0x2103, 0xB1, 0xD7, 0xF7, 0x2192,
    0x2190, 0x2191, 0x2193, 0x2026, 0x30FB, 0x300C, 0x300D, 0x25CB, 0x25CF,
];

/// The quick symbols to start with in this language
pub fn quick_defaults(language: &str) -> Vec<Recent> {
    if language == "ja" {
        QUICK_BUSINESS.iter().map(|&code| Recent { code, font: String::new() }).collect()
    } else {
        QUICK_DEFAULT.iter().map(|&code| Recent { code, font: "Arial".into() }).collect()
    }
}

/// Reads a list from settings.toml. An empty or missing quick list gives the defaults.
pub fn load(kind: Kind, app: &str, language: &str) -> Vec<Recent> {
    let max = if kind == Kind::Recent { MAX_RECENT } else { MAX_QUICK };
    match crate::settings::get(&setting_key(kind, app)) {
        Some(s) if !s.trim().is_empty() => from_setting(&s, max),
        _ if kind == Kind::Quick => quick_defaults(language),
        _ => Vec::new(),
    }
}

pub fn save(kind: Kind, app: &str, list: &[Recent]) {
    crate::settings::set(&setting_key(kind, app), &to_setting(list));
}

/// A symbol was inserted from the window: it goes to the front of both lists
pub fn remember(app: &str, language: &str, code: u32, font: &str) -> (Vec<Recent>, Vec<Recent>) {
    let mut recent = load(Kind::Recent, app, language);
    push_recent(&mut recent, code, font, MAX_RECENT);
    save(Kind::Recent, app, &recent);
    let mut quick = load(Kind::Quick, app, language);
    push_recent(&mut quick, code, font, MAX_QUICK);
    save(Kind::Quick, app, &quick);
    (recent, quick)
}

/// The blocks of [`BLOCKS`] that hold at least one of the codes (sorted), as indexes
pub fn ranges_for(codes: &[u32]) -> Vec<usize> {
    (0..BLOCKS.len())
        .filter(|&b| {
            let (a, z, _) = BLOCKS[b];
            let at = codes.partition_point(|&c| c < a);
            codes.get(at).is_some_and(|&c| c <= z)
        })
        .collect()
}

/// The block of a code, if one of [`BLOCKS`] holds it
pub fn block_of(code: u32) -> Option<usize> {
    BLOCKS.iter().position(|&(a, z, _)| a <= code && code <= z)
}

/// What the grid lists: the codes the font has that lie in a block, as one list
#[derive(Clone, Debug, Default)]
pub struct Glyphs {
    codes: Vec<u32>,
    /// (block, index of its first code in `codes`) for each block the font has
    starts: Vec<(usize, usize)>,
}

impl Glyphs {
    pub fn new(font_codes: &[u32]) -> Glyphs {
        let mut codes = Vec::new();
        let mut starts = Vec::new();
        for b in ranges_for(font_codes) {
            let (a, z, _) = BLOCKS[b];
            let from = font_codes.partition_point(|&c| c < a.max(0x20));
            let to = font_codes.partition_point(|&c| c <= z);
            if from < to {
                starts.push((b, codes.len()));
                codes.extend_from_slice(&font_codes[from..to]);
            }
        }
        Glyphs { codes, starts }
    }

    pub fn len(&self) -> usize {
        self.codes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    pub fn code(&self, i: usize) -> Option<u32> {
        self.codes.get(i).copied()
    }

    /// Position of a code in the list; `None` when the font has no such glyph
    pub fn index_of(&self, code: u32) -> Option<usize> {
        self.codes.binary_search(&code).ok()
    }

    /// The blocks the font has, with the index of their first code
    pub fn blocks(&self) -> &[(usize, usize)] {
        &self.starts
    }

    /// Which entry of [`Glyphs::blocks`] holds the code at this index
    pub fn block_slot(&self, i: usize) -> usize {
        self.starts.partition_point(|&(_, s)| s <= i).saturating_sub(1)
    }
}

/// A key that moves in the grid
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// Where a click or a key went: the grid, the recent row or the special list
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Area {
    Grid,
    Recent,
}

/// Parses the text of the code field: hex digits, more than 0x1F
pub fn parse_hex(text: &str) -> Option<u32> {
    let t = text.trim();
    if t.is_empty() || t.len() > 6 {
        return None;
    }
    let v = u32::from_str_radix(t, 16).ok()?;
    (v > 0x1F && char::from_u32(v).is_some()).then_some(v)
}

/// The text of the code field for a code: 5 capital hex digits
pub fn code_text(code: u32) -> String {
    format!("{code:05X}")
}

/// One of the 17 special characters (`SymbolTableDialog.js:726-743`)
pub struct Special {
    /// The character that is inserted
    pub code: u32,
    /// What the list shows in the character column
    pub shown: &'static str,
    /// The i18n key of the name
    pub label: &'static str,
    /// The shortcut writer has (Euro-Office's text), empty if none
    pub shortcut: &'static str,
}

pub const SPECIAL: [Special; 17] = [
    Special { code: 0x2014, shown: "\u{2014}", label: "sym_sp_emdash", shortcut: "Alt+Ctrl+Num -" },
    Special { code: 0x2013, shown: "\u{2013}", label: "sym_sp_endash", shortcut: "Ctrl+Num -" },
    Special { code: 0x2011, shown: "\u{2011}", label: "sym_sp_nbhyphen", shortcut: "Ctrl+Shift+_" },
    Special { code: 0x2003, shown: "", label: "sym_sp_emspace", shortcut: "" },
    Special { code: 0x2002, shown: "", label: "sym_sp_enspace", shortcut: "" },
    Special { code: 0x2005, shown: "", label: "sym_sp_qemspace", shortcut: "" },
    Special { code: 0xA0, shown: "\u{B0}", label: "sym_sp_nbspace", shortcut: "Ctrl+Shift+Space" },
    Special { code: 0xA9, shown: "\u{A9}", label: "sym_sp_copyright", shortcut: "Alt+Ctrl+G" },
    Special { code: 0xAE, shown: "\u{AE}", label: "sym_sp_registered", shortcut: "Alt+Ctrl+R" },
    Special { code: 0x2122, shown: "\u{2122}", label: "sym_sp_trademark", shortcut: "Alt+Ctrl+T" },
    Special { code: 0xA7, shown: "\u{A7}", label: "sym_sp_section", shortcut: "" },
    Special { code: 0xB6, shown: "\u{B6}", label: "sym_sp_pilcrow", shortcut: "" },
    Special { code: 0x2026, shown: "\u{2026}", label: "sym_sp_ellipsis", shortcut: "Alt+Ctrl+." },
    Special { code: 0x2018, shown: "\u{2018}", label: "sym_sp_soquote", shortcut: "" },
    Special { code: 0x2019, shown: "\u{2019}", label: "sym_sp_scquote", shortcut: "" },
    Special { code: 0x201C, shown: "\u{201C}", label: "sym_sp_doquote", shortcut: "" },
    Special { code: 0x201D, shown: "\u{201D}", label: "sym_sp_dcquote", shortcut: "" },
];

/// The state of the window, whichever editor hosts it
#[derive(Clone, Debug)]
pub struct SymbolDlg {
    /// The special characters tab is the one in front
    pub special_tab: bool,
    pub font: String,
    pub glyphs: Glyphs,
    /// Index of the selected cell in the grid
    pub sel: Option<usize>,
    /// First row shown
    pub top: usize,
    /// The keys go to the recent row
    pub in_recent: bool,
    pub recent_sel: Option<usize>,
    pub recents: Vec<Recent>,
    pub special_sel: usize,
    /// First row of the special list that shows
    pub special_top: usize,
    /// The writer window has the shortcut column
    pub shortcuts: bool,
    /// The size of the window (px)
    pub w: f32,
    pub h: f32,
    /// Which drop-down is open: 0 none, 1 font, 2 range
    pub menu: u8,
    /// The filter typed in the open drop-down
    pub menu_filter: String,
    /// First row of the open drop-down that shows
    pub menu_top: usize,
    /// Where the window stands, as the move from the middle of the editor (px), and the
    /// pointer and window position when a drag of the title started
    pub pos: (f32, f32),
    drag: Option<(f32, f32, f32, f32)>,
    /// (area, index, time in ms) of the last click, for the double-click
    last_click: Option<(u8, usize, u64)>,
}

impl SymbolDlg {
    pub fn new(shortcuts: bool, recents: Vec<Recent>) -> SymbolDlg {
        SymbolDlg {
            special_tab: false,
            font: String::new(),
            glyphs: Glyphs::default(),
            sel: None,
            top: 0,
            in_recent: false,
            recent_sel: None,
            recents,
            special_sel: 0,
            special_top: 0,
            shortcuts,
            w: WIDTH,
            h: HEIGHT + SPECIAL_EXTRA,
            menu: 0,
            menu_filter: String::new(),
            menu_top: 0,
            pos: (0.0, 0.0),
            drag: None,
            last_click: None,
        }
    }

    /// Changes the font and lists its codes. The selection stays on `keep` when the font has
    /// it, else it goes to the first code.
    pub fn set_font(&mut self, name: &str, font_codes: &[u32], keep: Option<u32>) {
        self.font = name.to_string();
        self.glyphs = Glyphs::new(font_codes);
        self.sel = keep.and_then(|c| self.glyphs.index_of(c)).or(if self.glyphs.is_empty() { None } else { Some(0) });
        self.top = 0;
    }

    pub fn selected_code(&self) -> Option<u32> {
        self.sel.and_then(|i| self.glyphs.code(i))
    }

    /// The symbol and font to insert: the recent cell when the keys are in the recent row
    pub fn chosen(&self) -> Option<(u32, String)> {
        if self.in_recent {
            let r = self.recents.get(self.recent_sel?)?;
            return Some((r.code, r.font.clone()));
        }
        self.selected_code().map(|c| (c, self.font.clone()))
    }

    pub fn code_field_text(&self) -> String {
        self.selected_code().map(code_text).unwrap_or_default()
    }

    /// Selects a code of the grid
    pub fn select_code(&mut self, code: u32) -> bool {
        match self.glyphs.index_of(code) {
            Some(i) => {
                self.sel = Some(i);
                self.in_recent = false;
                true
            }
            None => false,
        }
    }

    /// Typing in the code field: a value above 0x1F that the font has selects that code
    pub fn type_hex(&mut self, text: &str) -> bool {
        parse_hex(text).is_some_and(|c| self.select_code(c))
    }

    /// The entry of [`Glyphs::blocks`] the selection is in
    pub fn range_slot(&self) -> usize {
        self.sel.map(|i| self.glyphs.block_slot(i)).unwrap_or(0)
    }

    /// Choosing a block jumps to its first code
    pub fn goto_range(&mut self, slot: usize, cols: usize) {
        if let Some(&(_, start)) = self.glyphs.blocks().get(slot) {
            self.sel = Some(start);
            self.in_recent = false;
            self.top = start / cols.max(1);
        }
    }

    pub fn total_rows(&self, cols: usize) -> usize {
        self.glyphs.len().div_ceil(cols.max(1))
    }

    /// Scrolls so that the selected cell shows
    pub fn keep_in_view(&mut self, cols: usize, rows: usize) {
        let Some(i) = self.sel else { return };
        let r = i / cols.max(1);
        if r < self.top {
            self.top = r;
        } else if r >= self.top + rows {
            self.top = r + 1 - rows;
        }
        self.clamp_top(cols, rows);
    }

    pub fn clamp_top(&mut self, cols: usize, rows: usize) {
        let max = self.total_rows(cols).saturating_sub(rows);
        self.top = self.top.min(max);
    }

    /// The wheel and the scroll bar
    pub fn scroll(&mut self, delta_rows: isize, cols: usize, rows: usize) {
        self.top = (self.top as isize + delta_rows).max(0) as usize;
        self.clamp_top(cols, rows);
    }

    /// ← → ↑ ↓ Home End. In the grid they move through the whole list (↑ ↓ by one row of
    /// columns); in the recent row ← → Home End move within the row.
    pub fn key(&mut self, mv: Move, cols: usize, rows: usize) {
        if self.in_recent {
            let n = self.recents.len();
            if n == 0 {
                return;
            }
            let cur = self.recent_sel.unwrap_or(0);
            self.recent_sel = Some(match mv {
                Move::Left => cur.saturating_sub(1),
                Move::Right => (cur + 1).min(n - 1),
                Move::Home => 0,
                Move::End => n - 1,
                Move::Up | Move::Down => cur,
            });
            return;
        }
        let n = self.glyphs.len();
        if n == 0 {
            return;
        }
        let cur = self.sel.unwrap_or(0);
        let cols = cols.max(1);
        self.sel = Some(match mv {
            Move::Left => cur.saturating_sub(1),
            Move::Right => (cur + 1).min(n - 1),
            Move::Up => cur.saturating_sub(cols),
            Move::Down => (cur + cols).min(n - 1),
            Move::Home => 0,
            Move::End => n - 1,
        });
        self.keep_in_view(cols, rows);
    }

    /// Typing a printable character jumps to it when the font has it
    pub fn type_char(&mut self, c: char, cols: usize, rows: usize) -> bool {
        if (c as u32) <= 0x1F {
            return false;
        }
        let ok = self.select_code(c as u32);
        if ok {
            self.keep_in_view(cols, rows);
        }
        ok
    }

    /// A click on a cell. True when it is the second click on the same cell within 300 ms
    /// (`area` 0 grid, 1 recent row, 2 special list; `now_ms` any clock in milliseconds).
    pub fn click(&mut self, area: u8, index: usize, now_ms: u64) -> bool {
        let dbl = matches!(self.last_click, Some((a, i, t)) if a == area && i == index && now_ms.saturating_sub(t) <= DOUBLE_MS);
        self.last_click = if dbl { None } else { Some((area, index, now_ms)) };
        dbl
    }

    /// Selects what a click on a cell chose
    pub fn pick(&mut self, area: Area, index: usize) {
        match area {
            Area::Grid => {
                if index < self.glyphs.len() {
                    self.sel = Some(index);
                    self.in_recent = false;
                }
            }
            Area::Recent => {
                if index < self.recents.len() {
                    self.recent_sel = Some(index);
                    self.in_recent = true;
                }
            }
        }
    }

    /// Up and down in the special list
    pub fn special_key(&mut self, mv: Move) {
        let n = SPECIAL.len();
        self.special_sel = match mv {
            Move::Up | Move::Left => self.special_sel.saturating_sub(1),
            Move::Down | Move::Right => (self.special_sel + 1).min(n - 1),
            Move::Home => 0,
            Move::End => n - 1,
        };
        if self.special_sel < self.special_top {
            self.special_top = self.special_sel;
        } else if self.special_sel >= self.special_top + SPECIAL_ROWS {
            self.special_top = self.special_sel + 1 - SPECIAL_ROWS;
        }
    }

    /// Columns of the grid at the size of the window
    pub fn cols(&self) -> usize {
        cols(self.w - 32.0)
    }

    /// Rows of the grid at the size of the window
    pub fn rows(&self) -> usize {
        rows(grid_height(self.h, true))
    }

    /// The size of the window with the default kept as the least
    pub fn set_size(&mut self, w: f32, h: f32) {
        self.w = w.max(WIDTH);
        self.h = h.max(HEIGHT + SPECIAL_EXTRA);
    }
}

/// What the drawing tells the window to do (`ui::symboldlg`)
#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    /// The special characters tab (true) or the symbols tab
    Tab(bool),
    /// A press on a cell of the grid or the recent row, with the time in ms
    Cell(Area, usize, u64),
    /// A press on a row of the special list
    Special(usize, u64),
    /// Opens (1 font, 2 range) or closes (0) a drop-down
    OpenMenu(u8),
    PickFont(String),
    PickRange(usize),
    FocusCode,
    Insert,
    Close,
    /// The grid scroll bar moved to this first row
    ScrollTo(usize),
    /// The wheel over the grid, in rows
    ScrollRows(isize),
    /// The wheel over an open drop-down, in rows
    MenuScroll(isize),
    DragStart(f32, f32),
    DragTo(f32, f32),
    DragEnd,
    /// A cell of the ribbon's quick menu, and its last item "More symbols". These come from
    /// the menu, not from the window, so [`SymbolDlg::apply`] ignores them.
    Quick(usize),
    More,
}

/// What the host does after an event
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Nothing,
    /// Insert this symbol. `font` is the font of the grid or the recent cell and is `None`
    /// for a special character (the text keeps its font). `remember` puts it in the recent
    /// and quick lists, which special characters do not.
    Insert { code: u32, font: Option<String>, remember: bool },
    Close,
    /// The keys go to the code field
    FocusCode,
    /// The font or the selection changed: the code field shows `code_field_text`
    Changed,
}

impl SymbolDlg {
    /// Applies an event of the drawing. `codes_of` gives the cmap codes of a font by name.
    pub fn apply(&mut self, ev: Ev, codes_of: &dyn Fn(&str) -> Vec<u32>) -> Out {
        let (cols, rows) = (self.cols(), self.rows());
        match ev {
            Ev::Tab(sp) => {
                self.special_tab = sp;
                self.menu = 0;
                Out::Nothing
            }
            Ev::Cell(area, i, now) => {
                self.menu = 0;
                self.pick(area, i);
                let dbl = self.click(if area == Area::Grid { 0 } else { 1 }, i, now);
                if dbl {
                    return self.insert_chosen();
                }
                Out::Changed
            }
            Ev::Special(i, now) => {
                self.special_sel = i.min(SPECIAL.len() - 1);
                if self.click(2, i, now) {
                    return self.insert_chosen();
                }
                Out::Nothing
            }
            Ev::OpenMenu(m) => {
                self.menu = if self.menu == m { 0 } else { m };
                self.menu_filter.clear();
                self.menu_top = 0;
                if self.menu == 0 { Out::Nothing } else { Out::FocusCode }
            }
            Ev::PickFont(name) => {
                self.menu = 0;
                let keep = self.selected_code();
                let codes = codes_of(&name);
                self.set_font(&name, &codes, keep);
                self.in_recent = false;
                self.keep_in_view(cols, rows);
                Out::Changed
            }
            Ev::PickRange(slot) => {
                self.menu = 0;
                self.goto_range(slot, cols);
                self.clamp_top(cols, rows);
                Out::Changed
            }
            Ev::FocusCode => {
                self.menu = 0;
                Out::FocusCode
            }
            Ev::Insert => self.insert_chosen(),
            Ev::Close => Out::Close,
            Ev::ScrollTo(r) => {
                self.top = r;
                self.clamp_top(cols, rows);
                Out::Nothing
            }
            Ev::ScrollRows(d) => {
                self.scroll(d, cols, rows);
                Out::Nothing
            }
            Ev::MenuScroll(d) => {
                if self.special_tab && self.menu == 0 {
                    let max = SPECIAL.len() - SPECIAL_ROWS;
                    self.special_top = ((self.special_top as isize + d).max(0) as usize).min(max);
                } else {
                    self.menu_top = (self.menu_top as isize + d).max(0) as usize;
                }
                Out::Nothing
            }
            Ev::DragStart(x, y) => {
                self.drag = Some((x, y, self.pos.0, self.pos.1));
                Out::Nothing
            }
            Ev::DragTo(x, y) => {
                if let Some((x0, y0, px, py)) = self.drag {
                    self.pos = (px + x - x0, py + y - y0);
                }
                Out::Nothing
            }
            Ev::DragEnd => {
                self.drag = None;
                Out::Nothing
            }
            Ev::Quick(_) | Ev::More => Out::Nothing,
        }
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The Insert button, Enter and a double-click
    pub fn insert_chosen(&self) -> Out {
        if self.special_tab {
            let sp = &SPECIAL[self.special_sel.min(SPECIAL.len() - 1)];
            return Out::Insert { code: sp.code, font: None, remember: false };
        }
        match self.chosen() {
            Some((code, font)) => Out::Insert { code, font: Some(font).filter(|f| !f.is_empty()), remember: true },
            None => Out::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dlg() -> SymbolDlg {
        // 0x20-0x7E (95 codes), a gap, then 0x3012 and 0x3042-0x3044
        let mut codes: Vec<u32> = (0x20..=0x7E).collect();
        codes.extend([0x3012, 0x3042, 0x3043, 0x3044]);
        let mut d = SymbolDlg::new(true, vec![]);
        d.set_font("Test", &codes, None);
        d
    }

    #[test]
    fn the_index_maps_to_codes_across_the_gaps_between_blocks() {
        let d = dlg();
        assert_eq!(d.glyphs.len(), 99);
        assert_eq!(d.glyphs.code(94), Some(0x7E));
        assert_eq!(d.glyphs.code(95), Some(0x3012));
        assert_eq!(d.glyphs.index_of(0x3043), Some(97));
        assert_eq!(d.glyphs.index_of(0x7F), None);
        let blocks = d.glyphs.blocks();
        assert_eq!(blocks.len(), 3);
        assert_eq!(crate::unicode_blocks::BLOCKS[blocks[1].0].2, "CJK Symbols and Punctuation");
        assert_eq!(d.glyphs.block_slot(96), 2);
    }

    #[test]
    fn the_arrow_keys_stop_at_both_edges() {
        let mut d = dlg();
        d.key(Move::Left, 13, 4);
        assert_eq!(d.sel, Some(0));
        d.key(Move::Up, 13, 4);
        assert_eq!(d.sel, Some(0));
        d.key(Move::Down, 13, 4);
        assert_eq!(d.sel, Some(13));
        d.key(Move::Right, 13, 4);
        assert_eq!(d.sel, Some(14));
        d.key(Move::End, 13, 4);
        assert_eq!(d.sel, Some(98));
        d.key(Move::Right, 13, 4);
        d.key(Move::Down, 13, 4);
        assert_eq!(d.sel, Some(98));
        assert_eq!(d.top, d.total_rows(13) - 4, "the last row shows");
        d.key(Move::Home, 13, 4);
        assert_eq!((d.sel, d.top), (Some(0), 0));
        // In the recent row the arrows stay in the row
        d.recents = vec![Recent { code: 65, font: "A".into() }, Recent { code: 66, font: "B".into() }];
        d.pick(Area::Recent, 1);
        d.key(Move::Right, 13, 4);
        assert_eq!(d.recent_sel, Some(1));
        d.key(Move::Home, 13, 4);
        assert_eq!(d.recent_sel, Some(0));
        assert_eq!(d.chosen(), Some((65, "A".to_string())));
    }

    #[test]
    fn the_default_size_gives_13_columns_and_4_rows() {
        assert_eq!(cols(WIDTH - 32.0), 13);
        assert_eq!(rows(grid_height(HEIGHT + SPECIAL_EXTRA, true)), 4);
        assert_eq!(rows(grid_height(HEIGHT + SPECIAL_EXTRA + 66.0, true)), 6);
    }

    #[test]
    fn a_symbol_with_the_same_font_is_listed_once_and_the_lists_are_cut() {
        let mut l = Vec::new();
        push_recent(&mut l, 65, "A", 36);
        push_recent(&mut l, 66, "A", 36);
        push_recent(&mut l, 65, "B", 36);
        push_recent(&mut l, 65, "A", 36);
        assert_eq!(l.iter().map(|r| (r.code, r.font.as_str())).collect::<Vec<_>>(), [(65, "A"), (65, "B"), (66, "A")]);
        for c in 100..200 {
            push_recent(&mut l, c, "A", MAX_RECENT);
        }
        assert_eq!(l.len(), 36);
        assert_eq!(l[0].code, 199);
        let mut q = Vec::new();
        for c in 100..200 {
            push_recent(&mut q, c, "A", MAX_QUICK);
        }
        assert_eq!(q.len(), 25);
    }

    #[test]
    fn a_list_survives_the_settings_text() {
        let l = vec![Recent { code: 0x3012, font: "BIZ UDゴシック".into() }, Recent { code: 0x2022, font: "".into() }];
        assert_eq!(from_setting(&to_setting(&l), 36), l);
        assert!(from_setting("x Arial;1114112 Arial", 36).is_empty());
    }

    #[test]
    fn the_quick_defaults_are_25_and_the_business_set_is_for_japanese() {
        let en = quick_defaults("en");
        assert_eq!(en.len(), 25);
        assert_eq!((en[0].code, en[0].font.as_str()), (0x2022, "Arial"));
        let ja = quick_defaults("ja");
        assert_eq!(ja.len(), 25);
        assert_eq!(ja[0].code, 0x3012);
        assert!(ja.iter().all(|r| char::from_u32(r.code).is_some()));
    }

    #[test]
    fn the_code_field_takes_hex_above_0x1f_and_ignores_codes_the_font_lacks() {
        assert_eq!(parse_hex("3012"), Some(0x3012));
        assert_eq!(parse_hex("1F"), None);
        assert_eq!(parse_hex("20"), Some(0x20));
        assert_eq!(parse_hex("zz"), None);
        let mut d = dlg();
        assert!(d.type_hex("3012"));
        assert_eq!(d.selected_code(), Some(0x3012));
        assert!(!d.type_hex("E000"));
        assert_eq!(d.selected_code(), Some(0x3012));
        assert_eq!(d.code_field_text(), "03012");
        assert!(d.type_char('A', 13, 4));
        assert_eq!(d.selected_code(), Some(0x41));
        assert!(!d.type_char('\u{1}', 13, 4));
    }

    #[test]
    fn a_second_click_on_the_same_cell_within_300_ms_is_a_double_click() {
        let mut d = dlg();
        assert!(!d.click(0, 5, 1000));
        assert!(d.click(0, 5, 1250));
        assert!(!d.click(0, 5, 1300), "a double-click is used up");
        assert!(!d.click(0, 6, 2000));
        assert!(!d.click(0, 6, 2400));
        assert!(!d.click(0, 7, 2500));
    }

    #[test]
    fn events_choose_insert_and_keep_the_window_open() {
        let font_codes = |_: &str| -> Vec<u32> { (0x20..=0x7E).chain([0x3012]).collect() };
        let mut d = dlg();
        // A double-click on the 〒 cell inserts it with the font of the grid
        assert_eq!(d.apply(Ev::Cell(Area::Grid, 95, 100), &font_codes), Out::Changed);
        assert_eq!(d.apply(Ev::Cell(Area::Grid, 95, 200), &font_codes), Out::Insert { code: 0x3012, font: Some("Test".into()), remember: true });
        // A special character has no font and is not remembered
        d.apply(Ev::Tab(true), &font_codes);
        d.apply(Ev::Special(6, 1000), &font_codes);
        assert_eq!(d.insert_chosen(), Out::Insert { code: 0xA0, font: None, remember: false });
        // Choosing a font lists the codes of that font and keeps the selection when it has it
        d.apply(Ev::Tab(false), &font_codes);
        d.apply(Ev::OpenMenu(1), &font_codes);
        assert_eq!(d.menu, 1);
        d.apply(Ev::PickFont("Other".into()), &font_codes);
        assert_eq!((d.menu, d.font.as_str(), d.glyphs.len()), (0, "Other", 96));
        assert_eq!(d.selected_code(), Some(0x3012));
        // The title drag moves the window
        d.apply(Ev::DragStart(10.0, 10.0), &font_codes);
        d.apply(Ev::DragTo(30.0, 5.0), &font_codes);
        d.apply(Ev::DragEnd, &font_codes);
        d.apply(Ev::DragTo(99.0, 99.0), &font_codes);
        assert_eq!(d.pos, (20.0, -5.0));
    }

    #[test]
    fn choosing_a_range_jumps_to_its_first_code() {
        let mut d = dlg();
        d.goto_range(1, 13);
        assert_eq!(d.selected_code(), Some(0x3012));
        assert_eq!(d.range_slot(), 1);
        d.key(Move::End, 13, 4);
        assert_eq!(d.range_slot(), 2);
    }

    /// A test binary reads and writes a settings.toml in its own temporary home
    /// (`book::lang::home`), so this never touches the user's file.
    #[test]
    fn the_settings_round_trip_through_a_temporary_home() {
        save(Kind::Recent, "wtest", &[]);
        save(Kind::Quick, "wtest", &[]);
        let (r, q) = remember("wtest", "en", 0x3012, "Test Font");
        assert_eq!(r[0], Recent { code: 0x3012, font: "Test Font".into() });
        assert_eq!(q.len(), 25, "a new quick list starts from the defaults and keeps 25");
        assert_eq!(q[0].code, 0x3012);
        assert_eq!(load(Kind::Recent, "wtest", "en"), r);
        assert_eq!(load(Kind::Quick, "wtest", "en"), q);
        assert!(load(Kind::Recent, "ctest", "en").is_empty(), "each editor keeps its own list");
    }
}
