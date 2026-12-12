//! The colours and sizes of the window chrome (title bar, tab row, ribbon,
//! status bar, panels), in one place.
//!
//! The values are Euro-Office 9.3.8's: `theme-white` is its default light theme and
//! `theme-night` its default dark theme
//! (vendor/web-apps/apps/common/main/resources/less/colors-table-white.less and
//! colors-table-night.less; the default ids are in lib/util/themeinit.js). The text
//! colours that Euro-Office writes as black or white with an alpha are given here as the
//! solid colour they make on the toolbar. Only the accent colour of an app (the line under
//! the document tab, the selected tab) differs between the document and the spreadsheet.
//!
//! This file holds no drawing code, so the screens and the dialogs read the same numbers.

use gpui::{div, prelude::*, px, rgb, Div, Rgba};

/// Which editor the chrome is drawn for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum App {
    Doc,
    Sheet,
}

/// Sizes in logical pixels at 100% (Euro-Office measured at a device pixel ratio of 1).
pub mod size {
    /// Row of the open documents' tabs at the top of the window.
    pub const TAB_BAR_H: f32 = 28.0;
    /// Row with the quick buttons and the document name (`--toolbar-header-height`).
    pub const HEADER_H: f32 = 28.0;
    /// Row of the ribbon tabs.
    pub const RIBBON_TABS_H: f32 = 28.0;
    /// The ribbon card (`--toolbar-height-controls`).
    pub const RIBBON_H: f32 = 84.0;
    /// Status bar (`--statusbar-height`).
    pub const STATUS_H: f32 = 32.0;
    /// Corner of the ribbon card (`--border-radius-toolbar`).
    pub const RADIUS_TOOLBAR: f32 = 8.0;
    /// Corner of a ribbon tab (`--toolbar-tab-radius`).
    pub const RADIUS_TAB: f32 = 5.0;
    /// Side space of the ribbon card (`--layout-padding-toolbar`).
    pub const TOOLBAR_PAD_X: f32 = 10.0;
    /// Small button (`--x-small-btn-size`) and its icon.
    pub const BTN: f32 = 24.0;
    /// Big (two rows tall) button's icon (`--x-huge-btn-icon-size`).
    pub const BTN_HUGE_ICON: f32 = 28.0;
    /// Height of a field of the dialogs and the panels (`--form-control-size`).
    pub const CONTROL_H: f32 = 22.0;
}

/// The colours of one theme for one app.
#[derive(Clone, Copy, Debug)]
pub struct Chrome {
    pub dark: bool,
    /// Row of the open documents' tabs (the desktop editors' window tab bar).
    pub tab_bar: Rgba,
    /// Title row: quick buttons and document name (`--toolbar-header-*`).
    pub header_bg: Rgba,
    /// Text and icons on the title row (`--text-toolbar-header`, `--icon-toolbar-header`).
    pub header_fg: Rgba,
    /// Hover and pressed of a button on the title row.
    pub header_hover: Rgba,
    pub header_pressed: Rgba,
    /// Area behind the ribbon card, side panels and the empty space (`--background-pane`).
    pub pane: Rgba,
    /// Ribbon card, status bar, menus and dialogs (`--background-toolbar`, `--background-normal`).
    pub toolbar: Rgba,
    /// A selected ribbon tab (`--background-toolbar-tab`).
    pub tab_on: Rgba,
    /// Line of the status bar and the edges of the ribbon (`--border-toolbar`).
    pub border: Rgba,
    /// Thin separators between groups (`--border-divider`).
    pub divider: Rgba,
    /// Edge of an input field (`--border-regular-control`).
    pub control_border: Rgba,
    /// Hover, pressed, and pressed and hovered button (`--highlight-button-*`).
    pub hover: Rgba,
    pub pressed: Rgba,
    pub pressed_hover: Rgba,
    /// Normal text, secondary text (labels), disabled and hint text (`--text-normal`, `-secondary`, `-tertiary`).
    pub text: Rgba,
    pub text2: Rgba,
    pub text3: Rgba,
    /// Icons (`--icon-normal`).
    pub icon: Rgba,
    /// Accent of the app: the line under the active tab of the open documents, the sheet tab line.
    pub accent: Rgba,
    /// Primary dialog button and the focus ring of a field (`--background-primary-dialog-button`, `--border-control-focus`).
    pub primary: Rgba,
    pub primary_hover: Rgba,
    pub primary_pressed: Rgba,
    /// Edge of a focused input field (`--border-fill-input-focused`).
    pub input_focus: Rgba,
    /// Text selection (`--highlight-text-select`).
    pub select: Rgba,
    /// Behind the document pages (`--canvas-background`), the page or cell paper.
    pub canvas: Rgba,
    pub paper: Rgba,
    /// The 1 px line around a page (`--canvas-page-border`).
    pub page_border: Rgba,
    /// Column and row headings of the sheet (`--canvas-cell-title-*`).
    pub cell_title_bg: Rgba,
    pub cell_title_fg: Rgba,
    pub cell_title_border: Rgba,
    /// Scroll bar thumb, its hover and pressed colours, its border (`--canvas-scroll-*`).
    pub scroll_thumb: Rgba,
    pub scroll_thumb_hover: Rgba,
    pub scroll_thumb_pressed: Rgba,
    pub scroll_border: Rgba,
    pub scroll_border_hover: Rgba,
    pub scroll_border_pressed: Rgba,
    /// Arrow on a scroll bar button in its three states (`--canvas-scroll-arrow*`).
    pub scroll_arrow: Rgba,
    pub scroll_arrow_hover: Rgba,
    pub scroll_arrow_pressed: Rgba,
    /// The grip lines in the middle of a thumb (`--canvas-scroll-thumb-target*`).
    pub scroll_target: Rgba,
    pub scroll_target_hover: Rgba,
    pub scroll_target_pressed: Rgba,
    /// Handle of a ruler marker and the same when disabled (`--canvas-ruler-handle-border*`).
    pub ruler_handle: Rgba,
    pub ruler_handle_disabled: Rgba,
    /// The line around the ruler (`--canvas-ruler-border`).
    pub ruler_border: Rgba,
    /// Ruler (`--canvas-ruler-*`).
    pub ruler_bg: Rgba,
    pub ruler_margin: Rgba,
    pub ruler_mark: Rgba,
    /// Tooltip and popover (`--background-contrast-popover`, `--border-contrast-popover`).
    pub popover_bg: Rgba,
    pub popover_border: Rgba,
    /// Disabled controls are drawn at this opacity (`--component-disabled-opacity`).
    pub disabled_opacity: f32,
}

/// Euro-Office's accent of the document editor and the spreadsheet editor
/// (`--highlight-header-tab-underline-*`).
pub const ACCENT_DOC: u32 = 0x446995;
pub const ACCENT_SHEET: u32 = 0x3A8056;

/// The theme of the given appearance and app. `dark` selects `theme-night`, otherwise `theme-white`.
pub fn chrome(dark: bool, app: App) -> Chrome {
    let accent = rgb(match app {
        App::Doc => ACCENT_DOC,
        App::Sheet => ACCENT_SHEET,
    });
    if dark {
        Chrome {
            dark,
            tab_bar: rgb(0x1a1a1a),
            header_bg: rgb(0x222222),
            header_fg: rgb(0xf3f3f3),
            header_hover: rgb(0x585858),
            header_pressed: rgb(0x686868),
            pane: rgb(0x222222),
            toolbar: rgb(0x404040),
            tab_on: rgb(0x404040),
            border: rgb(0x585858),
            divider: rgb(0x585858),
            control_border: rgb(0x686868),
            hover: rgb(0x585858),
            pressed: rgb(0x686868),
            pressed_hover: rgb(0x7a7a7a),
            text: rgb(0xf3f3f3),
            text2: rgb(0xcecece),
            text3: rgb(0xb2b2b2),
            icon: rgb(0xeaeaea),
            // theme-night: the document tab line is lighter than the ribbon tab line
            accent: if app == App::Doc { rgb(0x4a87e7) } else { accent },
            primary: rgb(0x4a7be0),
            primary_hover: rgb(0x366cda),
            primary_pressed: rgb(0x2a5bb9),
            input_focus: rgb(0x4a7be0),
            select: rgb(0x3494fb),
            canvas: rgb(0x222222),
            paper: rgb(0xffffff),
            page_border: rgb(0xcccccc),
            cell_title_bg: rgb(0x222222),
            cell_title_fg: rgb(0xb2b2b2),
            cell_title_border: rgb(0x686868),
            scroll_thumb: rgb(0x404040),
            scroll_thumb_hover: rgb(0x686868),
            scroll_thumb_pressed: rgb(0x686868),
            scroll_border: rgb(0x686868),
            scroll_border_hover: rgb(0x7f7f7f),
            scroll_border_pressed: rgb(0xcecece),
            scroll_arrow: rgb(0xeaeaea),
            scroll_arrow_hover: rgb(0xeaeaea),
            scroll_arrow_pressed: rgb(0xffffff),
            scroll_target: rgb(0xeaeaea),
            scroll_target_hover: rgb(0xeaeaea),
            scroll_target_pressed: rgb(0xffffff),
            ruler_bg: rgb(0x222222),
            ruler_margin: rgb(0x585858),
            ruler_mark: rgb(0x969696),
            ruler_handle: rgb(0x969696),
            ruler_handle_disabled: rgb(0x484848),
            ruler_border: rgb(0x484848),
            popover_bg: rgb(0x404040),
            popover_border: rgb(0x585858),
            disabled_opacity: 0.4,
        }
    } else {
        Chrome {
            dark,
            tab_bar: rgb(0xeaeaea),
            header_bg: rgb(0xf3f3f3),
            header_fg: rgb(0x333333),
            header_hover: rgb(0xeaeaea),
            header_pressed: rgb(0xe1e1e1),
            pane: rgb(0xf3f3f3),
            toolbar: rgb(0xffffff),
            tab_on: rgb(0xffffff),
            border: rgb(0xcbcbcb),
            divider: rgb(0xeaeaea),
            control_border: rgb(0xe1e1e1),
            hover: rgb(0xeaeaea),
            pressed: rgb(0xe1e1e1),
            pressed_hover: rgb(0xbababa),
            text: rgb(0x333333),
            text2: rgb(0x666666),
            text3: rgb(0x999999),
            icon: rgb(0x444444),
            accent,
            primary: rgb(0x4473ca),
            primary_hover: rgb(0x2a5bb9),
            primary_pressed: rgb(0x1d4faf),
            input_focus: rgb(0x4473ca),
            select: rgb(0x3494fb),
            canvas: rgb(0xf3f3f3),
            paper: rgb(0xffffff),
            page_border: rgb(0xcccccc),
            cell_title_bg: rgb(0xf7f7f7),
            cell_title_fg: rgb(0x444444),
            cell_title_border: rgb(0xd8d8d8),
            scroll_thumb: rgb(0xf7f7f7),
            scroll_thumb_hover: rgb(0xc0c0c0),
            scroll_thumb_pressed: rgb(0xadadad),
            scroll_border: rgb(0xcbcbcb),
            scroll_border_hover: rgb(0xcbcbcb),
            scroll_border_pressed: rgb(0xadadad),
            scroll_arrow: rgb(0xadadad),
            scroll_arrow_hover: rgb(0xf7f7f7),
            scroll_arrow_pressed: rgb(0xf7f7f7),
            scroll_target: rgb(0xc0c0c0),
            scroll_target_hover: rgb(0xf7f7f7),
            scroll_target_pressed: rgb(0xf7f7f7),
            ruler_bg: rgb(0xffffff),
            ruler_margin: rgb(0xd9d9d9),
            ruler_mark: rgb(0x555555),
            ruler_handle: rgb(0x555555),
            ruler_handle_disabled: rgb(0xaaaaaa),
            ruler_border: rgb(0xcbcbcb),
            popover_bg: rgb(0xffffff),
            popover_border: rgb(0xcbcbcb),
            disabled_opacity: 0.4,
        }
    }
}

static DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tells the parts that have no view state of their own (tooltips) which theme is shown.
/// The screens call this when they draw.
pub fn set_dark(dark: bool) {
    DARK.store(dark, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the dark theme is shown (see [`set_dark`]).
pub fn is_dark() -> bool {
    DARK.load(std::sync::atomic::Ordering::Relaxed)
}

static TIPS_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Hides (or shows again) the tooltips that are built from now on. A screen sets this while a
/// drop-down is open, so that the tooltip of the button just pressed does not cover the menu.
pub fn set_tips_hidden(hidden: bool) {
    TIPS_HIDDEN.store(hidden, std::sync::atomic::Ordering::Relaxed);
}

/// A tooltip as Euro-Office draws it: the popover colour, a 1 px line, 5 px above and
/// below and 12 px at the sides, the normal text size, at most 300 px wide, a soft shadow.
pub fn tooltip(text: gpui::SharedString, scale: f32) -> Div {
    // While a drop-down is open no tooltip is drawn (see `set_tips_hidden`)
    if TIPS_HIDDEN.load(std::sync::atomic::Ordering::Relaxed) {
        return div();
    }
    let c = chrome(is_dark(), App::Doc);
    div()
        .px(px(12.0))
        .py(px(5.0))
        .max_w(px(300.0))
        .bg(c.popover_bg)
        .text_color(c.text)
        .text_size(px(scale * 11.0))
        .border_1()
        .border_color(c.control_border)
        .shadow_md()
        .child(text)
}

/// The ribbon card: the ribbon's buttons on a white rounded card that stands on the pane,
/// with 10 px at the sides and 4 px below, 84 px tall (Euro-Office's toolbar).
pub fn ribbon_card(buttons: Div, c: &Chrome, scale: f32) -> Div {
    div()
        .px(px(size::TOOLBAR_PAD_X))
        .pb(px(4.0))
        .bg(c.pane)
        .child(
            buttons
                .h(px(scale * size::RIBBON_H))
                .rounded(px(size::RADIUS_TOOLBAR))
                .bg(c.toolbar)
                .shadow_sm()
                .flex()
                .flex_col()
                .justify_center(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_is_euro_office_theme_white() {
        let c = chrome(false, App::Sheet);
        assert_eq!(c.header_bg, rgb(0xf3f3f3));
        assert_eq!(c.toolbar, rgb(0xffffff));
        assert_eq!(c.accent, rgb(0x3a8056));
        assert_eq!(chrome(false, App::Doc).accent, rgb(0x446995));
    }

    #[test]
    fn dark_is_euro_office_theme_night() {
        let c = chrome(true, App::Doc);
        assert_eq!(c.header_bg, rgb(0x222222));
        assert_eq!(c.toolbar, rgb(0x404040));
        assert_eq!(c.hover, rgb(0x585858));
    }
}
