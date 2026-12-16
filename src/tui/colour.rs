//! The colours a face asks for, as the terminal can draw them: how many it
//! can, and the nearest of those to each request.
//!
//! Design: `doc/architettura-editor.typ, <tui>`.
use crossterm::style::Color as CrossColor;
use rsedit_core::{Color, NAMED_COLORS, XTERM_COLORS};

/// How much colour this terminal can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorDepth {
    /// The sixteen palette entries and nothing else.
    Ansi16,
    /// The 256-colour cube.
    Ansi256,
    /// 24-bit colour.
    TrueColor,
}

impl ColorDepth {
    /// Windows Terminal sets WT_SESSION even when neither of the usual
    /// colour hints is set. Only trust it on the Windows host.
    pub fn detect() -> ColorDepth {
        let windows_terminal =
            cfg!(windows) && std::env::var_os("WT_SESSION").is_some_and(|id| !id.is_empty());
        ColorDepth::from_env(
            std::env::var("COLORTERM").ok().as_deref(),
            std::env::var("TERM").ok().as_deref(),
            windows_terminal,
        )
    }

    /// Keep a conservative fallback for unknown terminals. NO_COLOR is
    /// handled separately by the renderer for every colour depth.
    pub fn from_env(
        colorterm: Option<&str>,
        term: Option<&str>,
        windows_terminal: bool,
    ) -> ColorDepth {
        let colorterm = colorterm.unwrap_or_default().to_ascii_lowercase();
        let term = term.unwrap_or_default().to_ascii_lowercase();
        if colorterm.contains("truecolor")
            || colorterm.contains("24bit")
            || (windows_terminal && term != "dumb")
        {
            return ColorDepth::TrueColor;
        }
        if term.contains("256color") {
            return ColorDepth::Ansi256;
        }
        ColorDepth::Ansi16
    }
}

/// Returns the squared distance between A and B in RGB.
fn distance(a: (u8, u8, u8), b: (u8, u8, u8)) -> u32 {
    let d = |x: u8, y: u8| {
        let diff = x as i32 - y as i32;
        (diff * diff) as u32
    };
    d(a.0, b.0) + d(a.1, b.1) + d(a.2, b.2)
}

/// Returns the RGB of COLOR, for an index of the cube or of the greys, which
/// no theme changes, or for an RGB.
fn rgb(color: Color) -> (u8, u8, u8) {
    color.to_rgb(&XTERM_COLORS)
}

/// Returns the slot of the sixteen-colour palette nearest to COLOR, by the
/// core's [`NAMED_COLORS`], which are in the palette's order. The slot shows
/// the colour the terminal's palette gives it.
fn nearest_palette_slot(color: (u8, u8, u8)) -> u8 {
    NAMED_COLORS
        .iter()
        .enumerate()
        .min_by_key(|(_, (_, entry))| distance(color, rgb(*entry)))
        .map(|(i, _)| i as u8)
        .expect("the palette is not empty")
}

/// Returns the entry of the 256-colour table nearest to COLOR: the nearer of
/// the cube's, 16 to 231, and the grey ramp's, 232 to 255.
fn nearest_cube_slot(color: (u8, u8, u8)) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let axis = |v: u8| {
        LEVELS
            .iter()
            .enumerate()
            .min_by_key(|(_, level)| (v as i32 - **level as i32).abs())
            .map(|(i, _)| i)
            .expect("LEVELS is not empty")
    };
    let (r, g, b) = (axis(color.0), axis(color.1), axis(color.2));
    let cube_index = 16 + 36 * r + 6 * g + b;
    let cube_rgb = (LEVELS[r], LEVELS[g], LEVELS[b]);

    let grey_step = ((color.0 as u32 + color.1 as u32 + color.2 as u32) / 3).clamp(8, 238);
    let grey_slot = ((grey_step - 8) / 10).min(23) as u8;
    let grey_level = (8 + 10 * grey_slot as u32) as u8;
    let grey_rgb = (grey_level, grey_level, grey_level);

    if distance(color, grey_rgb) < distance(color, cube_rgb) {
        232 + grey_slot
    } else {
        cube_index as u8
    }
}

/// Returns the colour a terminal of DEPTH draws for COLOR: an index as it
/// is, where the terminal has it, so that it shows in the terminal's own
/// palette; an RGB as it is in 24 bits; the entry of its table nearest to the
/// RGB otherwise.
pub fn resolve(color: Color, depth: ColorDepth) -> CrossColor {
    match (color, depth) {
        (Color::Indexed(index), ColorDepth::TrueColor | ColorDepth::Ansi256) => {
            CrossColor::AnsiValue(index)
        }
        (Color::Indexed(index @ 0..=15), ColorDepth::Ansi16) => CrossColor::AnsiValue(index),
        (Color::Rgb(r, g, b), ColorDepth::TrueColor) => CrossColor::Rgb { r, g, b },
        (color, ColorDepth::Ansi256) => CrossColor::AnsiValue(nearest_cube_slot(rgb(color))),
        (color, ColorDepth::Ansi16) => CrossColor::AnsiValue(nearest_palette_slot(rgb(color))),
    }
}
