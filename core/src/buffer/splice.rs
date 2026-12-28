//! An edit as what it left alone: how much of the text at its start, and how
//! much at its end. What a cache knows of the text below an edit moves by it,
//! rather than being worked out again.
//!
//! Design: `doc/architettura-editor.typ, <cache-testo>`.

/// An edit to a sequence -- a text's characters, or its lines -- by how many
/// items it left alone at either end. An item below the edit keeps its
/// distance from the end, so edits made in a row are one, that left alone the
/// least that any of them did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Splice {
    pub head: usize,
    pub tail: usize,
    /// How many items there were, and how many there are.
    pub before: usize,
    pub after: usize,
}

impl Splice {
    /// Returns the first item below the edit, as it was numbered before it.
    pub fn below(&self) -> usize {
        self.before - self.tail
    }

    /// Returns where the edit left the item that was at AT, or `None` when it
    /// was one of those edited.
    pub fn moved(&self, at: usize) -> Option<usize> {
        if at < self.head {
            return Some(at);
        }
        let past = at.checked_sub(self.below())?;
        Some((self.after - self.tail).saturating_add(past))
    }

    /// Returns the one edit that this and NEXT, made after it, are.
    fn then(&self, next: &Self) -> Self {
        Self {
            head: self.head.min(next.head),
            tail: self.tail.min(next.tail),
            before: self.before,
            after: next.after,
        }
    }
}

/// An edit to a buffer's text, by its characters and by its lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    pub chars: Splice,
    pub lines: Splice,
}

impl Edit {
    /// Returns where the edit left the start of LINE, which is above the text
    /// edited, or below it: the first line edited starts where it did.
    pub fn line_start(&self, line: usize) -> usize {
        if line <= self.lines.head {
            line
        } else {
            line + self.lines.after - self.lines.before
        }
    }

    /// Returns the one edit that this and NEXT, made after it, are, unless
    /// there is text between them that both left alone: a word typed is one.
    pub fn joined(&self, next: &Self) -> Option<Self> {
        let (this, chars) = (&self.chars, &next.chars);
        let touch = chars.head <= this.after - this.tail && this.head <= chars.below();
        touch.then(|| Self {
            chars: this.then(chars),
            lines: self.lines.then(&next.lines),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NEW items in place of those from FROM to TO, of BEFORE.
    fn splice(before: usize, from: usize, to: usize, new: usize) -> Splice {
        Splice {
            head: from,
            tail: before - to,
            before,
            after: before - (to - from) + new,
        }
    }

    #[test]
    fn what_is_below_an_edit_moves_by_what_it_added() {
        let edit = splice(6, 2, 4, 5);
        let moved: Vec<_> = (0..6).map(|at| edit.moved(at)).collect();
        assert_eq!(moved, [Some(0), Some(1), None, None, Some(7), Some(8)]);
    }

    #[test]
    fn edits_that_touch_are_one_that_moves_what_they_move() {
        // The characters say whether they touch; the lines go the same way.
        let edit = |chars| Edit {
            chars,
            lines: chars,
        };
        let first = splice(20, 6, 8, 3);
        for from in 0..=21 {
            for to in from..=21 {
                let next = splice(21, from, to, 2);
                let joined = edit(first).joined(&edit(next));
                assert_eq!(joined.is_some(), from <= 9 && to >= 6, "{from}..{to}");
                let Some(joined) = joined else { continue };
                for at in 0..20 {
                    let twice = first.moved(at).and_then(|at| next.moved(at));
                    assert_eq!(joined.chars.moved(at), twice, "{at}, {from}..{to}");
                }
                assert_eq!(joined.lines, joined.chars);
            }
        }
    }
}
