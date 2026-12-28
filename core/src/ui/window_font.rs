//! The font a front end with a window draws in: what the settings ask for,
//! `gui-font-family`, `gui-font-size` and `gui-line-spacing`; and the fonts
//! there are, which only the program that opens the window can list, and
//! gives the editor a function for.
//!
//! Design: `doc/architettura-editor.typ, <gui-font>`.
use std::sync::OnceLock;

/// The size of the text in a window, in points, unless `gui-font-size` says
/// otherwise.
pub const DEFAULT_FONT_SIZE: f32 = 16.0;

/// The smallest and the largest size of the text in a window: below the
/// first it cannot be read, above the second too little fits.
pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 40.0;

/// The room between two rows of a window, in points, unless
/// `gui-line-spacing` says otherwise, and the most there can be.
pub const DEFAULT_LINE_SPACING: f32 = 2.0;
pub const MAX_LINE_SPACING: f32 = 40.0;

/// The font the settings ask a window to draw in.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowFont {
    /// The families, or the files, to look for, in order: the first there is
    /// is drawn with. None for the front end's own.
    pub families: Vec<String>,
    /// The size, in points, between [`MIN_FONT_SIZE`] and [`MAX_FONT_SIZE`].
    pub size: f32,
    /// The room between two rows, in points, from 0 to [`MAX_LINE_SPACING`].
    pub line_spacing: f32,
}

impl Default for WindowFont {
    fn default() -> Self {
        WindowFont {
            families: Vec::new(),
            size: DEFAULT_FONT_SIZE,
            line_spacing: DEFAULT_LINE_SPACING,
        }
    }
}

/// A family of fonts of the system, as `font-family-list` gives it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FontFamily {
    pub name: String,
    /// Whether its characters are all as wide, as a grid of cells needs.
    pub monospaced: bool,
}

/// What lists the fonts: what [`provide_fonts`] was given, once, at the start.
static FONTS: OnceLock<fn() -> Vec<FontFamily>> = OnceLock::new();

/// Gives the editor LIST, which returns the families a window can draw with,
/// sorted by name: what `font-family-list` calls, each time. Called before
/// the editor is made, so that init.lisp can ask already. Only the first call
/// counts.
pub fn provide_fonts(list: fn() -> Vec<FontFamily>) {
    let _ = FONTS.set(list);
}

/// Returns the families a window can draw with: none unless
/// [`provide_fonts`] gave a way to list them.
pub(crate) fn font_families() -> Vec<FontFamily> {
    FONTS.get().map(|list| list()).unwrap_or_default()
}
