//! What the screen shows, apart from any front end: the windows and how they
//! share the frame, how one is composed into rows, highlights, a gutter and a
//! status line, which ones scroll together, the findings drawn over a buffer,
//! the faces and the theme, the menus, the rows of the echo area, the frame a
//! front end draws, what a front end can draw, how large a buffer's scaled
//! text is drawn, and the font of a window.
//!
//! Design: `doc/architettura-editor.typ, <frame>`.
mod compose;
mod dialog;
mod echo_area;
mod faces;
pub(crate) mod fill_column;
mod findings;
mod frame;
mod front_end;
mod gutter;
pub mod layout;
mod menu;
mod mode_line;
pub(crate) mod scroll_groups;
mod tab_bar;
mod terminal;
mod text_scale;
pub mod visibility;
pub(crate) mod visual_lines;
pub mod width;
mod window_font;
mod windows;

#[cfg(test)]
pub(crate) use compose::region_highlights;
pub use compose::{
    ComposeSettings, CursorShape, Highlight, NEVER_RECENTER, RenderableWindowView, SearchMarks,
    Separator, SpotMarks, compose_layout, window_highlights,
};
pub(crate) use compose::{hl_line_highlights, window_scale};
pub use dialog::DialogLayout;
pub use echo_area::echo_rows;
pub use faces::{Color, Face, NAMED_COLORS, Style, Theme, UnderlineStyle, XTERM_COLORS};
pub use fill_column::FillColumnGuide;
pub use findings::{BufferFindings, FindingMark, FindingMarks, finding_message_at};
pub use mode_line::{
    DirectoryStyle, ModeLineDirectory, ModeLineFormat, ModeLineSegment, ModeLineSpan,
};
pub use visibility::Visibility;
pub use tab_bar::{
    DEFAULT_TAB_BAR_LABEL_FORMAT, TabBar, TabBarAction, TabBarFaces, TabId, TabLabel,
    expand_tab_label,
};
pub(crate) use terminal::{TERMINAL, TerminalScreen, TerminalScreens, cell_style};
pub(crate) use text_scale::{
    DEFAULT_TEXT_SCALE_STEP, MAX_TEXT_SCALE_STEP, float_rect, scaled_cells, text_scale_steps_within,
};
// For the tests, which check the arithmetic on its own.
#[cfg(test)]
pub(crate) use text_scale::{MAX_TEXT_SCALE, MIN_TEXT_SCALE, frame_cells, text_scale};
// For the tests, which try a registry of their own.
#[cfg(test)]
pub(crate) use faces::Registry as FaceRegistry;
pub use frame::FrameSnapshot;
pub use front_end::Capabilities;
pub use gutter::{GutterCell, GutterSpec, LineNumbers};
pub use menu::{
    MENU_SEPARATOR, Menu, MenuItem, MenuItemId, MenuKind, MenuRequest, is_menu_separator,
};
pub(crate) use window_font::font_families;
pub use window_font::{
    DEFAULT_FONT_SIZE, DEFAULT_LINE_SPACING, FontFamily, MAX_FONT_SIZE, MAX_LINE_SPACING,
    MIN_FONT_SIZE, WindowFont, provide_fonts,
};
pub(crate) use windows::split_rects;
pub use windows::{
    AnchorDrag, AnchorPhase, Division, FloatingWindow, Focus, LayoutNode, Orientation, Prompt, Rect, Side, SplitPath,
    ScrollGroup, Window, WindowId, WindowRows,
};
// For the tests, which check the layout against it.
#[cfg(test)]
pub use windows::MIN_DRAGGED_WIDTH;
// For the tests, which check the scrolling rule on its own.
#[cfg(test)]
pub use compose::follow_point;
