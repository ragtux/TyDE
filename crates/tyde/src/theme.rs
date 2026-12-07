//! Every colour, font and size of the "Desk" look in one place.
//!
//! The values are read off the mockups in `docs/design/*.dc.html`; each token names the
//! role it plays there, never the place it is used. `Theme` is a gpui global, so a dark
//! theme is a second constructor beside [`Theme::light`] and a `cx.set_global` away.
//! Sizes that do not change with the theme live in [`metrics`].

use gpui::{rgb, rgba, App, Global, Hsla, SharedString};

#[derive(Clone)]
pub struct Theme {
    // ---- surfaces --------------------------------------------------------------
    /// The desk: the window behind the page, and the track of a segmented switch.
    pub desk: Hsla,
    /// Toolbar, side panels, status bar.
    pub chrome: Hsla,
    /// The page, fields, the selected segment, the source editor.
    pub paper: Hsla,
    /// The line between chrome surfaces.
    pub border: Hsla,
    /// A lighter line inside a paper surface (under the source breadcrumb).
    pub border_subtle: Hsla,

    // ---- text ------------------------------------------------------------------
    /// Chrome text.
    pub text: Hsla,
    /// Unselected rows and segments, the status bar.
    pub text_secondary: Hsla,
    /// Labels, kinds, the breadcrumb.
    pub text_muted: Hsla,
    /// Line numbers, a switched-off segment.
    pub text_faint: Hsla,
    /// Text typeset on the page.
    pub ink: Hsla,
    /// Text on an accent fill.
    pub on_accent: Hsla,

    // ---- the one accent --------------------------------------------------------
    /// Cobalt: the app mark, the primary button, the active tab's rule, the caret.
    pub accent: Hsla,
    /// A pressed or hovered link.
    pub accent_strong: Hsla,
    /// The selected row of a tree.
    pub accent_selection: Hsla,
    /// The block under the caret, the "not a project" band.
    pub accent_wash: Hsla,
    /// The outline of an accent wash.
    pub accent_wash_border: Hsla,

    // ---- status and syntax -----------------------------------------------------
    /// "Compiled", and strings in source.
    pub success: Hsla,
    /// A warning's squiggle.
    pub warning: Hsla,
    /// An error: the compile state when the document does not compile.
    pub danger: Hsla,
    /// Named arguments in source, the "modified" mark of a file.
    pub syntax_param: Hsla,
    /// Math in source.
    pub syntax_math: Hsla,
    pub sketch_strong: Hsla,

    // ---- shadows ---------------------------------------------------------------
    /// The page on the desk: a tight contact shadow and a wide soft one.
    pub page_shadow_near: Hsla,
    pub page_shadow_far: Hsla,
    /// The selected segment of a switch.
    pub segment_shadow: Hsla,
    /// A hovered row or button on chrome.
    pub hover: Hsla,

    // ---- fonts -----------------------------------------------------------------
    pub ui_font: SharedString,
    pub mono_font: SharedString,
    pub serif_font: SharedString,
}

impl Global for Theme {}

/// The families of the look, bundled with the app (`assets::fonts`), then what to take should
/// registering them have failed.
///
/// The stand-ins are ordered by one thing first: families installed as one file per
/// weight come before variable fonts (the Noto families here), because gpui at the pinned
/// commit draws a variable font at its default weight whatever weight is asked for, and
/// the design leans on semibold.
const UI_FONTS: &[&str] = &[
    crate::assets::UI_FONT,
    "Fira Sans",
    "Open Sans",
    "DejaVu Sans",
    "Noto Sans",
];
const MONO_FONTS: &[&str] = &[
    crate::assets::MONO_FONT,
    "Fira Mono",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
];
const SERIF_FONTS: &[&str] = &[
    crate::assets::SERIF_FONT,
    "Source Serif Pro",
    "TeX Gyre Pagella",
    "DejaVu Serif",
    "Noto Serif",
];

/// The three families resolved against the installed fonts.
#[derive(Clone)]
pub struct Fonts {
    pub ui: SharedString,
    pub mono: SharedString,
    pub serif: SharedString,
}

impl Fonts {
    pub fn resolve(cx: &App) -> Self {
        let installed = cx.text_system().all_font_names();
        let pick = |wanted: &'static [&'static str]| -> SharedString {
            let found = wanted.iter().find(|w| installed.iter().any(|i| i == *w));
            if found != wanted.first() {
                eprintln!(
                    "tyde: font {:?} is not available; using {:?}",
                    wanted[0],
                    found.unwrap_or(&"the system default")
                );
            }
            // An unknown family makes gpui fall back to its own default.
            SharedString::new_static(found.copied().unwrap_or(wanted[0]))
        };
        Fonts {
            ui: pick(UI_FONTS),
            mono: pick(MONO_FONTS),
            serif: pick(SERIF_FONTS),
        }
    }
}

impl Theme {
    pub fn light(fonts: Fonts) -> Self {
        let c = |hex: u32| -> Hsla { rgb(hex).into() };
        let ca = |hex: u32| -> Hsla { rgba(hex).into() };
        Theme {
            desk: c(0xDDE2E6),
            chrome: c(0xF3F5F7),
            paper: c(0xFFFFFF),
            border: c(0xCBD2D9),
            border_subtle: c(0xE4E7EB),

            text: c(0x1F2933),
            text_secondary: c(0x3E4C59),
            text_muted: c(0x52606D),
            text_faint: c(0x7B8794),
            ink: c(0x16191D),
            on_accent: c(0xFFFFFF),

            accent: c(0x2443C2),
            accent_strong: c(0x182E8A),
            accent_selection: c(0xDCE2F8),
            accent_wash: c(0xEEF1FB),
            accent_wash_border: c(0xC3CCF0),

            success: c(0x0B6B4F),
            warning: c(0xB7791F),
            danger: c(0xB42318),
            syntax_param: c(0x8A3B12),
            syntax_math: c(0x6B2FA0),
            sketch_strong: c(0x9AA5B1),

            // rgba(31,41,51, 0.2 / 0.12 / 0.18) in the mockups.
            page_shadow_near: ca(0x1F293333),
            page_shadow_far: ca(0x1F29331F),
            segment_shadow: ca(0x1F29332E),
            hover: ca(0x1F29330F),

            ui_font: fonts.ui,
            mono_font: fonts.mono,
            serif_font: fonts.serif,
        }
    }

    /// The current theme. Cloned so a view can keep using it while it borrows `cx`.
    pub fn get(cx: &App) -> Theme {
        cx.global::<Theme>().clone()
    }
}

/// Sizes in logical pixels, as the mockups give them.
pub mod metrics {
    // ---- type ------------------------------------------------------------------
    pub const UI_FONT_SIZE: f32 = 13.;
    /// The browser's `normal` for Inter, which the mockups leave unset.
    pub const UI_LINE_HEIGHT: f32 = 1.25;
    /// Kinds in the document tree, the shortcut in "Go to anything".
    pub const UI_MONO_SMALL: f32 = 11.;
    /// Token names in the Inspector.
    pub const UI_MONO: f32 = 12.;
    pub const STATUS_FONT_SIZE: f32 = 12.;
    pub const INSPECTOR_TITLE_SIZE: f32 = 15.;

    // ---- window ----------------------------------------------------------------
    pub const WINDOW_WIDTH: f32 = 1360.;
    pub const WINDOW_HEIGHT: f32 = 860.;
    pub const WINDOW_MIN_WIDTH: f32 = 720.;
    pub const WINDOW_MIN_HEIGHT: f32 = 420.;

    // ---- toolbar ---------------------------------------------------------------
    pub const TOOLBAR_HEIGHT: f32 = 44.;
    pub const TOOLBAR_PAD_X: f32 = 12.;
    pub const TOOLBAR_GAP: f32 = 16.;
    pub const TOOLBAR_GROUP_GAP: f32 = 10.;
    pub const APP_MARK: f32 = 26.;
    pub const APP_MARK_RADIUS: f32 = 6.;
    pub const APP_MARK_FONT_SIZE: f32 = 15.;
    pub const BUTTON_RADIUS: f32 = 6.;
    pub const BUTTON_PAD_X: f32 = 14.;
    pub const BUTTON_PAD_Y: f32 = 6.;
    pub const FIELD_PAD_X: f32 = 10.;
    pub const FIELD_PAD_Y: f32 = 5.;
    /// Between "Go to anything" and its shortcut.
    pub const GOTO_GAP: f32 = 24.;

    // ---- segmented switch (the mode switch, the Inspector's choices) -----------
    pub const SEGMENT_TRACK_PAD: f32 = 2.;
    pub const SEGMENT_TRACK_RADIUS: f32 = 7.;
    pub const SEGMENT_RADIUS: f32 = 5.;
    pub const SEGMENT_PAD_X: f32 = 14.;
    pub const SEGMENT_PAD_Y: f32 = 5.;

    // ---- side panels -----------------------------------------------------------
    pub const LEFT_PANEL_WIDTH: f32 = 264.;
    pub const RIGHT_PANEL_WIDTH: f32 = 300.;
    pub const PANEL_MIN_WIDTH: f32 = 180.;
    pub const PANEL_MAX_WIDTH: f32 = 520.;
    /// What the centre keeps when a panel is dragged wide.
    pub const CENTRE_MIN_WIDTH: f32 = 320.;
    /// The strip at a panel's inner edge that takes the resize drag.
    pub const RESIZE_HANDLE: f32 = 5.;
    pub const TAB_ROW_PAD_X: f32 = 14.;
    pub const TAB_ROW_PAD_TOP: f32 = 10.;
    pub const TAB_GAP: f32 = 16.;
    pub const TAB_PAD_BOTTOM: f32 = 8.;
    pub const TAB_RULE: f32 = 2.;
    pub const TREE_PAD_X: f32 = 6.;
    pub const TREE_PAD_Y: f32 = 8.;
    pub const TREE_ROW_PAD_X: f32 = 8.;
    pub const TREE_ROW_GAP: f32 = 1.;
    /// A line of UI text and `TREE_ROW_PAD_Y` above and below it.
    pub const TREE_ROW_HEIGHT: f32 = 26.;
    /// One level of a tree.
    pub const TREE_INDENT: f32 = 12.;
    pub const TREE_ROW_RADIUS: f32 = 5.;
    pub const TREE_KIND_WIDTH: f32 = 22.;
    pub const TREE_KIND_GAP: f32 = 8.;
    pub const INSPECTOR_PAD: f32 = 14.;
    pub const INSPECTOR_GAP: f32 = 16.;
    pub const INSPECTOR_FIELD_GAP: f32 = 6.;
    pub const INSPECTOR_ROW_GAP: f32 = 10.;
    pub const SWATCH: f32 = 14.;
    pub const SWATCH_RADIUS: f32 = 3.;
    pub const CHECKBOX: f32 = 14.;

    // ---- the desk and the page -------------------------------------------------
    pub const DESK_PAD_X: f32 = 24.;
    pub const DESK_PAD_Y: f32 = 28.;
    // ---- page view (centre/page.rs) ---------------------------------------------
    /// Between two pages on the desk.
    pub const PAGE_GAP: f32 = 20.;
    /// The ring around the caret's block: 2 px, 3 px off the block (the mockup's outline).
    pub const PAGE_RING_WIDTH: f32 = 2.;
    pub const PAGE_RING_OFFSET: f32 = 3.;
    pub const PAGE_RING_RADIUS: f32 = 3.;
    /// How far the source overlay reaches past the block on each side.
    pub const PAGE_OVERLAY_OUTSET: f32 = 40.;
    pub const PAGE_OVERLAY_MIN_WIDTH: f32 = 420.;
    pub const PAGE_SCROLLBAR: f32 = 8.;
    /// The sheet listing the errors of a document that never compiled.
    pub const PAGE_DIAGNOSTICS_WIDTH: f32 = 680.;
    pub const PAGE_SHADOW_NEAR_Y: f32 = 1.;
    pub const PAGE_SHADOW_NEAR_BLUR: f32 = 3.;
    pub const PAGE_SHADOW_FAR_Y: f32 = 12.;
    pub const PAGE_SHADOW_FAR_BLUR: f32 = 32.;

    // ---- source ----------------------------------------------------------------
    pub const SOURCE_FONT_SIZE: f32 = 12.5;
    /// 12.5 px at a line height of 1.7, on whole pixels.
    pub const SOURCE_LINE_HEIGHT: f32 = 21.;
    pub const SOURCE_PAD_X: f32 = 14.;
    pub const SOURCE_PAD_Y: f32 = 10.;
    pub const SOURCE_GUTTER_GAP: f32 = 14.;
    pub const SOURCE_TAB_PAD_X: f32 = 12.;
    pub const SOURCE_TAB_PAD_Y: f32 = 6.;
    pub const SOURCE_TAB_STRIP_PAD_X: f32 = 8.;
    pub const SOURCE_TAB_STRIP_PAD_TOP: f32 = 6.;
    pub const SOURCE_CRUMB_PAD_Y: f32 = 4.;

    // ---- the editor (crate::editor) ----------------------------------------------
    /// The caret: the mockup's 2 × 15 px cobalt bar.
    pub const EDITOR_CARET_WIDTH: f32 = 2.;
    pub const EDITOR_CARET_HEIGHT: f32 = 15.;
    pub const EDITOR_BLINK_MS: u64 = 530;
    /// Rows kept between the caret and the top or bottom edge when scrolling to it.
    pub const EDITOR_SCROLL_MARGIN_ROWS: f32 = 3.;
    pub const EDITOR_SCROLLBAR_WIDTH: f32 = 8.;
    pub const EDITOR_SCROLLBAR_MIN: f32 = 24.;
    /// A drag past the edge scrolls a step this often.
    pub const EDITOR_AUTOSCROLL_MS: u64 = 30;
    /// The current-line band reaches this far left of the text.
    pub const EDITOR_LINE_BAND_PAD: f32 = 4.;
    /// A diagnostic's dot in the gutter's margin.
    pub const EDITOR_MARKER: f32 = 6.;
    pub const EDITOR_HOVER_MAX_WIDTH: f32 = 480.;
    /// The one-line field: mono at `UI_MONO`, on a row this tall.
    pub const EDITOR_FIELD_LINE_HEIGHT: f32 = 18.;
    pub const EDITOR_FIELD_PAD_Y: f32 = 2.;
    pub const EDITOR_FIND_INSET: f32 = 8.;
    pub const EDITOR_FIND_FIELD_WIDTH: f32 = 220.;

    // ---- status bar ------------------------------------------------------------
    pub const STATUS_PAD_X: f32 = 14.;
    pub const STATUS_PAD_Y: f32 = 6.;
    pub const STATUS_GAP: f32 = 20.;

    // ---- side panels' content (shell/left_panel.rs, shell/inspector.rs) --------
    /// The open/shut mark of an include in the document tree, in the indent before it.
    pub const OUTLINE_DISCLOSURE: f32 = 12.;
    /// The included file's name beside its title in the document tree.
    pub const OUTLINE_FILE_MAX: f32 = 96.;
    pub const COMPONENT_ROW_PAD_Y: f32 = 6.;
    /// A stepper's buttons, the Components tab's insert button.
    pub const STEPPER: f32 = 20.;
    /// A value shown in a field box.
    pub const FIELD_BOX_PAD_X: f32 = 8.;
    pub const FIELD_BOX_PAD_Y: f32 = 6.;
    /// The project offer: the band under the toolbar.
    pub const OFFER_BAND_PAD_X: f32 = 14.;
    pub const OFFER_BAND_PAD_Y: f32 = 8.;
}

// ---- the editor's colours (crate::editor) ----------------------------------------------
// Derived from the tokens above, so they follow a dark theme without tokens of their own.
impl Theme {
    /// A find match in the text.
    pub fn find_match(&self) -> Hsla {
        Hsla {
            a: 0.22,
            ..self.warning
        }
    }

    /// The find match the selection is on.
    pub fn find_current(&self) -> Hsla {
        Hsla {
            a: 0.45,
            ..self.warning
        }
    }
}
