//! The window a question is asked in when its answers are buttons: its rows,
//! its place in the frame, and which button a cell of the frame is on.
//!
//! Design: `doc/architettura-editor.typ, <domande>`.
use super::width::{cells, char_cells};
use super::{Face, Highlight, Rect, RenderableWindowView};

/// The widest a row of a question may be, in cells: one as wide as the frame
/// would be read from one side of the screen to the other.
const MAX_WIDTH: usize = 70;

/// The cells between two buttons on a row.
const GAP: usize = 2;

/// A button as it is drawn, `[ Yes ]`, in the window's own cells.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Button {
    row: usize,
    cell: usize,
    width: usize,
    /// Where it starts and ends in the text of its row, in characters, as
    /// [`Highlight`] counts.
    chars: (usize, usize),
}

/// A question and its buttons, laid out for a frame: computed once for each
/// frame and kept until the next, so that a click falls on what was drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogLayout {
    /// Where the rows go, in the frame's cells: the border is around it.
    rect: Rect,
    lines: Vec<String>,
    buttons: Vec<Button>,
}

impl DialogLayout {
    /// Lays QUESTION out over a button for each of LABELS, in the middle of
    /// AREA; `None` when AREA has no room for the border, a row of the
    /// question and every button, or when there is no button.
    ///
    /// The question is broken between words, at [`MAX_WIDTH`] cells or where
    /// AREA ends, and a question with more rows than fit loses the last ones,
    /// an ellipsis in their place: the buttons are never what is cut. They go
    /// on as many rows as they need.
    pub fn new(question: &str, labels: &[String], area: Rect) -> Option<Self> {
        // A cell on each side for the border, and one more between it and the
        // text.
        let widest = area.width.checked_sub(4)?.min(MAX_WIDTH);
        let button_rows = rows_of_buttons(labels, widest)?;
        // The border, a row of the question at least, and an empty row
        // between the two.
        let question_rows = area
            .height
            .checked_sub(2 + 1 + button_rows.len())
            .filter(|rows| *rows > 0)?;

        let mut question = wrap(question, widest);
        if question.len() > question_rows {
            question.truncate(question_rows);
            if let Some(last) = question.last_mut() {
                *last = format!("{}…", super::width::cut(last, 0, widest.saturating_sub(1)));
            }
        }

        let text_width = question
            .iter()
            .map(|row| cells(row))
            .chain(button_rows.iter().map(|row| row_width(row)))
            .max()?;
        let width = text_width + 2;
        let mut lines: Vec<String> = question.iter().map(|row| format!(" {row}")).collect();
        lines.push(String::new());
        let mut buttons = Vec::new();
        for row in &button_rows {
            let mut line = " ".repeat((width - row_width(row)) / 2);
            for (index, button) in row.iter().enumerate() {
                if index > 0 {
                    line.push_str(&" ".repeat(GAP));
                }
                let start = line.chars().count();
                let cell = cells(&line);
                line.push_str(button);
                buttons.push(Button {
                    row: lines.len(),
                    cell,
                    width: cells(button),
                    chars: (start, line.chars().count()),
                });
            }
            lines.push(line);
        }
        let height = lines.len();
        Some(Self {
            rect: Rect {
                x: area.x + ((area.width - width) / 2) as isize,
                y: area.y + ((area.height - height) / 2) as isize,
                width,
                height,
            },
            lines,
            buttons,
        })
    }

    /// Returns whether the cell (X, Y) of the frame is on the window, its
    /// border included.
    pub fn contains(&self, x: isize, y: isize) -> bool {
        Rect {
            x: self.rect.x - 1,
            y: self.rect.y - 1,
            width: self.rect.width + 2,
            height: self.rect.height + 2,
        }
        .contains(x, y)
    }

    /// Returns which button, in the order of the labels, the cell (X, Y) of
    /// the frame is on.
    pub fn button_at(&self, x: isize, y: isize) -> Option<usize> {
        self.buttons.iter().position(|button| {
            Rect {
                x: self.rect.x + button.cell as isize,
                y: self.rect.y + button.row as isize,
                width: button.width,
                height: 1,
            }
            .contains(x, y)
        })
    }

    /// Returns the window as a front end draws any other, with the button
    /// SELECTED in a face of its own and the cursor on its label.
    pub fn view(&self, selected: usize) -> RenderableWindowView {
        let highlights = self
            .buttons
            .iter()
            .enumerate()
            .map(|(index, button)| Highlight {
                row: button.row,
                start_col: button.chars.0,
                end_col: button.chars.1,
                face: if index == selected {
                    Face::DIALOG_BUTTON_SELECTED
                } else {
                    Face::DIALOG_BUTTON
                },
                style: None,
            })
            .collect();
        RenderableWindowView {
            rect: self.rect,
            // No buffer is shown, and the question is all there is to say.
            title: Some(String::new()),
            is_focused: true,
            // Past the bracket and the space of `[ Yes ]`.
            cursor_rel_pos: self
                .buttons
                .get(selected)
                .map(|button| (button.cell + 2, button.row)),
            lines: self.lines.clone(),
            highlights,
            anchor: None,
            has_border: true,
            ..Default::default()
        }
    }
}

/// Returns LABELS drawn as buttons, in rows of WIDTH cells at most; `None`
/// when there are none, or when one alone is wider.
fn rows_of_buttons(labels: &[String], width: usize) -> Option<Vec<Vec<String>>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for label in labels {
        let button = format!("[ {label} ]");
        if cells(&button) > width {
            return None;
        }
        match rows.last_mut() {
            Some(row) if row_width(row) + GAP + cells(&button) <= width => row.push(button),
            _ => rows.push(vec![button]),
        }
    }
    (!rows.is_empty()).then_some(rows)
}

/// Returns how many cells ROW takes, the gaps between its buttons included.
fn row_width(row: &[String]) -> usize {
    row.iter().map(|button| cells(button)).sum::<usize>() + GAP * row.len().saturating_sub(1)
}

/// Returns TEXT in rows of WIDTH cells at most, one at least: broken at its
/// newlines, then between words, and inside a word only when the word alone
/// is wider, as a long path is.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for line in text.trim_end().lines() {
        let mut row = String::new();
        for word in line.split_whitespace() {
            if !row.is_empty() && cells(&row) + 1 + cells(word) > width {
                rows.push(std::mem::take(&mut row));
            }
            if !row.is_empty() {
                row.push(' ');
            }
            for c in word.chars() {
                if !row.is_empty() && cells(&row) + char_cells(c) > width {
                    rows.push(std::mem::take(&mut row));
                }
                row.push(c);
            }
        }
        rows.push(row);
    }
    if rows.is_empty() {
        rows.push(String::new());
    }
    rows
}
