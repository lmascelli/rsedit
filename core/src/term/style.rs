//! The styles of a terminal's cells: the colors, the terminal's own, by index
//! or RGB, and the attributes SGR sets. A cell holds only the index of its
//! style in the terminal's table, which holds each style once.
//!
//! Design: `doc/architettura-editor.typ, <term-griglia>`.
use std::collections::HashMap;

/// The most styles a table holds: a cell keeps the index in 16 bits.
pub(crate) const STYLE_LIMIT: usize = 1 << 16;

/// A color of a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Color {
    /// The terminal's own foreground or background, the theme's.
    #[default]
    Default,
    /// One of xterm's 256, from 0 to 255: the first 16 are the theme's.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// How a cell is underlined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Underline {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// The style of a cell. The default is the terminal's colors and no
/// attribute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct CellStyle {
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) underline: Underline,
    /// The color of the underline; `Default` is the foreground's.
    pub(crate) underline_color: Color,
    pub(crate) bold: bool,
    pub(crate) dim: bool,
    pub(crate) italic: bool,
    pub(crate) blink: bool,
    pub(crate) reverse: bool,
    pub(crate) hidden: bool,
    pub(crate) strike: bool,
}

/// The styles of a terminal's cells, each once, by index. Index 0 is the
/// default style.
pub(crate) struct StyleTable {
    styles: Vec<CellStyle>,
    index: HashMap<CellStyle, u16>,
}

impl StyleTable {
    pub(crate) fn new() -> Self {
        StyleTable {
            styles: vec![CellStyle::default()],
            index: HashMap::from([(CellStyle::default(), 0)]),
        }
    }

    /// Returns the style at INDEX; the default one past the end.
    pub(crate) fn get(&self, index: u16) -> &CellStyle {
        self.styles
            .get(usize::from(index))
            .unwrap_or(&self.styles[0])
    }

    /// Returns how many styles the table holds.
    pub(crate) fn len(&self) -> usize {
        self.styles.len()
    }

    /// Returns the index of STYLE, adding it if it is new; `None` if it is new
    /// and the table is full.
    pub(crate) fn intern(&mut self, style: CellStyle) -> Option<u16> {
        if let Some(&index) = self.index.get(&style) {
            return Some(index);
        }
        if self.styles.len() == STYLE_LIMIT {
            return None;
        }
        let index = self.styles.len() as u16;
        self.styles.push(style);
        self.index.insert(style, index);
        Some(index)
    }

    /// Keeps only the styles whose index USED marks, and the default one, in
    /// their order. Returns the new index of each old one: 0 for one dropped.
    pub(crate) fn retain(&mut self, used: &[bool]) -> Vec<u16> {
        let mut remap = vec![0; self.styles.len()];
        let old = std::mem::take(&mut self.styles);
        self.index.clear();
        for (n, style) in old.into_iter().enumerate() {
            if n == 0 || used.get(n).copied().unwrap_or(false) {
                remap[n] = self.styles.len() as u16;
                self.index.insert(style, remap[n]);
                self.styles.push(style);
            }
        }
        remap
    }
}
