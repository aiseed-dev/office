//! Which buttons stand where on the ribbon of the sheet: the layout of Euro-Office's spreadsheet
//! editor (its Toolbar.template and tab views).

/// The icons of the buttons that are large, with their caption under the icon
pub(super) const LARGE: &[&str] = &[
    "instable", "insimage-c", "insshape", "inschart", "autosum", "recent", "cell-format",
    "pagemargins", "pageorient", "pagesize", "printarea", "macros", "data-from-text",
    "custom-sort", "setfilter", "python", "subtotal", "group", "pivot-insert", "td-header",
    "td-total", "coauth-mode", "co-addcomment", "co-chat", "co-history", "prot-encrypt",
    "prot-sign", "prot-doc", "freeze", "pen", "highlighter", "eraser", "add-pivot", "inscheckbox",
    "insrecommend", "inssparkline", "ins-comment", "inshyperlink", "insslicer", "instext",
    "editheader", "insequation", "inssymbol", "pagebreak", "printtitles", "rtl-sheet",
    "img-movefrwd", "img-movebkwd", "img-align", "img-group", "shapes-merge", "colorschemas",
    "additional-formula", "btn-finance", "btn-logic", "text", "datetime", "lookup", "math", "more",
    "named-range-huge", "watch-window", "calculate", "data-external-links", "text-column",
    "rem-duplicates", "data-validation", "goal-seek", "ungroup", "sheet-view", "view-normal",
    "view-pagebreak", "theme", "darkmode", "insertimage", "select-tool", "protect-workbook",
    "protect-sheet", "protect-range", "scale",
];

/// The buttons Euro-Office locks while a cell is being edited (Common.enumLock.editCell in the
/// lock lists of its Toolbar.js)
pub(super) const EDIT_LOCKED: &[&str] = &[
    "copystyle", "fillparag", "borders", "top", "middle", "bottom", "wrap", "text-orient",
    "phonetic-show", "phonetic-edit", "align-left", "align-center", "align-right", "align-just",
    "merge", "direction", "sort-desc", "sort-asc", "setfilter", "clear-filter", "format",
    "currency", "percents", "comma", "digit-dec", "digit-inc", "cell-ins", "cell-del",
    "cell-format", "condformat", "table-tpl", "cell-styles", "instable", "large-table", "insimage",
    "insshape", "inscheckbox", "insrecommend", "inschart", "inssparkline", "co-addcomment",
    "inshyperlink", "insslicer", "instext", "insequation", "colorschemas", "pageorient",
    "pagemargins", "pagesize", "printarea", "pagebreak", "scale", "printtitles", "rtl-sheet",
];

/// The tabs after Home. "‖" is a separator, "[" and "]" hold the small buttons that stand over
/// each other, "+id" is a small button with its caption, and any other id is a large button when
/// its icon is in [`LARGE`]. "§" ends the buttons that Euro-Office has: the ones after it are this
/// program's own and give way first. Buttons of the tab that the table does not name come last
pub(super) const TAB_ROWS: &[(&str, &[&str])] = &[
    ("Insert", &[
        "pivot-insert", "instable", "large-table", "‖", "insimage", "insshape",
        "inscheckbox", "‖", "insrecommend", "inschart", "inssparkline",
        "‖", "co-addcomment", "inshyperlink", "‖", "insslicer",
        "‖", "instext", "edit-header", "‖", "insequation", "inssymbol",
    ]),
    ("Draw", &["draw-select", "‖", "pen", "highlighter", "eraser"]),
    ("Layout", &[
        "pagemargins", "pageorient", "pagesize", "printarea", "pagebreak",
        "edit-header", "scale", "printtitles",
        "‖", "rtl-sheet", "‖", "[", "+print-gridlines", "+print-headings", "]",
        "‖", "img-movefrwd", "img-movebkwd", "img-align", "img-group",
        "shapes-merge", "‖", "colorschemas",
        // Buttons of this program that Euro-Office does not have
        "§", "[", "+fit-pages", "+printarea-add", "]", "[", "+show-breaks", "]",
    ]),
    ("Formula", &[
        "insert-function", "‖", "sum", "fn-recent", "fn-financial", "fn-logical",
        "fn-text", "fn-datetime", "fn-lookup", "fn-math", "fn-more",
        "‖", "defname",
        "‖", "[", "+trace-prec", "+trace-dep", "]",
        "[", "+remove-arrows", "+show-formulas", "]",
        "watch", "‖", "calc-mode",
    ]),
    ("Data", &[
        "data-from-text", "‖", "data-external-links", "‖",
        "[", "setfilter", "clear-filter", "]", "[", "sort-asc", "sort-desc", "]",
        "‖", "custom-sort", "‖", "text-column", "rem-duplicates", "data-validation",
        "‖", "goal-seek", "‖", "group", "ungroup",
        // Buttons of this program that Euro-Office does not have
        "§", "[", "+dv-mark", "]", "[", "+show-details", "+hide-details", "]", "subtotal",
    ]),
    ("Collaboration", &[
        "coauth-mode", "‖", "co-addcomment", "[", "co-delcomment", "co-showcomment", "]",
        "‖", "co-chat", "‖", "co-history",
        // Buttons of this program that Euro-Office does not have
        "§", "+track-changes",
    ]),
    ("Protection", &[
        "prot-encrypt", "prot-sign", "‖", "prot-book", "prot-doc", "prot-range",
        "‖", "[", "+cell-lock", "+cell-hide-formula", "]",
        // Buttons of this program that Euro-Office does not have
        "§", "[", "+prot-allow", "+read-only-rec", "]", "[", "+recover", "+recover-every", "]",
    ]),
    ("View", &[
        "sheet-view", "‖", "view-normal", "view-pagebreak", "‖",
        "zoom-in",
        "‖", "darkmode", "‖", "freeze",
        "‖", "[", "+formula-bar", "+show-headings", "]",
        "[", "+show-gridlines", "+show-zeros", "]",
        "‖", "[", "+show-toolbar", "]", "[", "+show-left", "+show-right", "]",
        // Buttons of this program that Euro-Office does not have
        "‖", "macros", "[", "+macros-record", "+macros-pause", "]",
        "§", "[", "+split", "]", "[", "ui-bigger", "ui-smaller", "]", "terminal",
    ]),
];

pub(super) enum HomeGroup {
    /// Two rows of small buttons
    Pair(&'static [&'static str], &'static [&'static str]),
    Large(&'static str),
    /// The gallery of the cell styles
    Styles,
}

/// The Home tab: every group is two rows of small buttons, the Format button is large, and the
/// gallery stands before Replace and Select all
pub(super) const HOME_GROUPS: &[HomeGroup] = &[
    HomeGroup::Pair(&["copy", "cut"], &["paste", "copystyle"]),
    HomeGroup::Pair(
        &["fontname", "fontsize", "incfont", "decfont", "changecase", "phonetic-show"],
        &["bold", "italic", "underline", "strikeout", "subscript", "fontcolor",
          "fillparag", "borders"],
    ),
    HomeGroup::Pair(
        &["top", "middle", "bottom", "wrap", "text-orient"],
        &["align-left", "align-center", "align-right", "align-just", "align-dist",
          "merge", "direction"],
    ),
    HomeGroup::Pair(&["sum", "fill-num"], &["defname", "clear"]),
    HomeGroup::Pair(&["sort-asc", "sort-desc"], &["setfilter", "clear-filter"]),
    HomeGroup::Pair(&["format"], &["currency", "percents", "comma", "digit-dec", "digit-inc"]),
    HomeGroup::Pair(&["cell-ins"], &["cell-del"]),
    HomeGroup::Large("cell-format"),
    HomeGroup::Pair(&["condformat"], &["table-tpl"]),
    HomeGroup::Styles,
    HomeGroup::Pair(&["replace"], &["selectall"]),
];

/// Buttons the Home table has and Euro-Office's Home tab does not
pub(super) const NOT_ON_HOME: &[&str] = &["cell-styles"];

/// The macro buttons stand last in a tab, whatever order the table has them in (as in
/// Euro-Office's View tab)
pub(super) const MACRO_BUTTONS: [&str; 3] = ["macros", "macros-record", "macros-pause"];
