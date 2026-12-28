//! The UTF-8 gap buffer: its marks from characters to bytes and its line
//! index, checked against a reading of the text after every change, on the
//! walks that could wear the marks away, and how its storage grows. What
//! every implementation of `BufferTrait` has to do is checked in
//! `buffer_conformance_tests`.
//!
//! Design: `doc/architettura-editor.typ, <gap-buffer-utf8>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, utf8_gap_buffer::Utf8GapBuffer};

    /// A text of LENGTH characters, a mixture of widths from one byte to four,
    /// with a newline every so often.
    fn mixed(length: usize) -> String {
        const PIECES: [char; 7] = ['a', 'é', ' ', '✓', 'b', '𝄞', '\n'];
        (0..length).map(|i| PIECES[(i * 7 + i / 3) % 7]).collect()
    }

    #[test]
    fn a_new_text_is_indexed_whole() {
        let text = Utf8GapBuffer::from(mixed(5_000).as_str());
        text.assert_index_valid();
        assert_eq!(text.to_string(), mixed(5_000));
        Utf8GapBuffer::default().assert_index_valid();
    }

    /// Point walked across the text a character at a time, forwards and
    /// back, stops on every mark in turn: the marks must all still be there.
    #[test]
    fn walking_point_across_the_text_keeps_its_marks() {
        let mut text = Utf8GapBuffer::from(mixed(3_000).as_str());
        while text.cursor_move_forward() {}
        text.assert_index_valid();
        while text.cursor_move_backward() {}
        text.assert_index_valid();
    }

    /// Typing a little just after the start of a stretch, at each visit, does
    /// not let the stretch ahead grow without bound.
    #[test]
    fn typing_at_each_visit_keeps_the_marks_close() {
        let mut text = Utf8GapBuffer::from(mixed(2_000).as_str());
        for _ in 0..20 {
            text.move_gap(301);
            for _ in 0..200 {
                text.insert('é');
            }
            text.move_gap(0);
            text.assert_index_valid();
        }
    }

    /// Deleting the character a mark is on takes the mark: done at mark after
    /// mark, the marks either side must not drift apart.
    #[test]
    fn deleting_at_each_mark_keeps_the_marks_close() {
        let mut text = Utf8GapBuffer::from(mixed(6_000).as_str());
        let mut at = 257;
        while at < text.len() {
            text.move_gap(at);
            text.delete();
            text.assert_index_valid();
            at += 255;
        }
    }

    /// A text of one-byte characters reads a position as its byte; one that
    /// gains a character of several bytes, and then loses it, goes from one
    /// way to the other and back.
    #[test]
    fn a_text_that_loses_its_last_wide_character_is_read_by_position_again() {
        let mut text = Utf8GapBuffer::from("abc\ndef\n");
        text.assert_index_valid();
        text.move_gap(5);
        text.insert('é');
        text.assert_index_valid();
        assert_eq!(text.at(6), Some('e'));
        text.cursor_move_forward();
        text.cursor_move_backward();
        text.delete();
        text.assert_index_valid();
        assert_eq!(text.at(5), Some('e'));
        assert_eq!(text.to_string(), "abc\ndef\n");
    }

    /// A character read after point, then a character typed at point: the
    /// characters after point move by one, and a read near the first one
    /// finds where they are now, not where they were.
    #[test]
    fn typing_moves_what_a_read_after_point_found() {
        let line = "àbcdéfghìjklmnòpqrstù\n";
        let mut text = Utf8GapBuffer::from(line.repeat(40).as_str());
        let mut model: Vec<char> = line.repeat(40).chars().collect();
        text.move_gap(30);
        for c in ['é', 'x', '✓', 'b'] {
            for (pos, &expected) in model.iter().enumerate().take(110).skip(100) {
                assert_eq!(text.at(pos), Some(expected));
            }
            text.insert(c);
            model.insert(text.cursor_pos_1d() - 1, c);
            // From the character after the last one read: a few steps on.
            for pos in [110, 111, 113, 109, 30, 500] {
                assert_eq!(text.at(pos), Some(model[pos]), "at {pos} after {c}");
            }
        }
        for (pos, &expected) in model.iter().enumerate().take(110).skip(100) {
            assert_eq!(text.at(pos), Some(expected));
        }
        text.delete();
        model.remove(text.cursor_pos_1d());
        for pos in [110, 111, 113, 109, 500] {
            assert_eq!(text.at(pos), Some(model[pos]), "at {pos} after a deletion");
        }
        text.assert_index_valid();
    }

    /// Random edits and moves, the indexes checked after every one.
    #[test]
    fn random_edits_keep_the_indexes_true() {
        const ALPHABET: [char; 6] = ['x', '\n', 'é', '✓', '𝄞', ' '];
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        let mut text = Utf8GapBuffer::from(mixed(1_500).as_str());
        for _ in 0..1_500 {
            match next(6) {
                0 | 1 => text.insert(ALPHABET[next(ALPHABET.len())]),
                2 => text.delete(),
                3 => {
                    for _ in 0..next(400) {
                        text.insert(ALPHABET[next(ALPHABET.len())]);
                    }
                }
                _ => {
                    let target = next(text.len() + 1);
                    text.move_gap(target);
                }
            }
            text.assert_index_valid();
        }
    }

    /// What lies on one side of the cursor is read where it is, with the
    /// character across it; what lies across it, in a copy of the text.
    #[test]
    fn the_text_on_one_side_of_the_cursor_is_searched_with_no_copy() {
        let mut text = Utf8GapBuffer::from("uno è\ndue");
        text.move_gap(5);
        let read = |text: &Utf8GapBuffer, from, to| {
            text.with_haystack(from, to, |side| side.as_str().to_string())
        };
        assert_eq!(read(&text, 0, 5), "uno è\n");
        assert_eq!(read(&text, 5, 9), "è\ndue");
        text.insert('€');
        assert_eq!(read(&text, 2, 4), "uno è€\n");
        assert_eq!(read(&text, 7, 7), "€\ndue");
        assert!(!text.is_copied());
        assert_eq!(read(&text, 5, 7), "uno è€\ndue");
        assert!(text.is_copied());
    }

    /// Typed into until the gap is full and grows, at every character: the
    /// gap keeps room for what it repeats at its edges.
    #[test]
    fn a_gap_almost_full_still_repeats_the_characters_across_it() {
        for typed in ['a', 'é', '𝄞'] {
            let mut text = Utf8GapBuffer::from("𝄞𝄞");
            text.move_gap(1);
            let first = text.storage_len();
            while first - text.to_string().len() > 40 {
                text.insert(typed);
            }
            for _ in 0..40 {
                text.insert(typed);
                text.assert_index_valid();
            }
            assert!(text.storage_len() > first, "the gap has grown");
        }
    }

    /// A text read whole has room for a sixty-fourth of it to be typed; once
    /// full, the gap grows by an eighth of the text, not by the text: a large
    /// file does not double in memory at the first keys typed in it.
    #[test]
    fn the_gap_grows_by_an_eighth_of_the_text() {
        let mut text = Utf8GapBuffer::from("a".repeat(1 << 20).as_str());
        assert_eq!(text.storage_len(), (1 << 20) + (1 << 20) / 64);
        text.move_gap(1 << 19);
        for _ in 0..10_000 {
            text.insert('✓');
        }
        text.assert_index_valid();
        assert!(
            text.storage_len() <= (1 << 20) + 30_000 + (1 << 20) / 8 + 4096,
            "{} bytes",
            text.storage_len()
        );
    }
}
