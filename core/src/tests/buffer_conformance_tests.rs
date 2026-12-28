//! What any [`BufferTrait`] implementation has to do, asked of each of them:
//! the properties are written once against `B`, and each implementation is
//! instantiated at the bottom. A property assumes only the trait; a test that
//! needs to know the implementation belongs with that implementation.
//!
//! Design: `doc/architettura-editor.typ, <gap-buffer>`.
#[cfg(test)]
mod tests {
    use crate::buffer::BufferTrait;
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::buffer::utf8_gap_buffer::Utf8GapBuffer;

    /// Text with a bit of everything: several lines, a multi-byte character, a
    /// character outside the basic plane, and an empty line.
    const SAMPLE: &str = "fn main() {\n    let s = \"héllo\";\n\n    // ✓ done\n}\n";

    // ----------------------------------------------------------------
    // The properties
    // ----------------------------------------------------------------

    /// `chars_from` and `at` describe the same text, from every offset: where
    /// two readings disagree, it is at an internal boundary, which could be
    /// anywhere.
    fn streaming_agrees_with_indexing<B: BufferTrait>(buf: &B) {
        let len = buf.len();
        // Past the end as well: a stream that runs off the end must stop, not
        // panic and not wrap.
        for pos in 0..=len + 2 {
            let streamed: Vec<char> = buf.chars_from(pos).collect();
            let indexed: Vec<char> = (pos..len).filter_map(|at| buf.at(at)).collect();
            assert_eq!(streamed, indexed, "reading from offset {pos}");
        }
    }

    fn chars_from_agrees_with_at<B: BufferTrait>() {
        let buf = B::from(SAMPLE);
        streaming_agrees_with_indexing(&buf);
    }

    /// The same, with point moved all over the buffer first: an
    /// implementation may arrange its storage around point, as a gap buffer
    /// does.
    fn chars_from_agrees_wherever_point_is<B: BufferTrait>() {
        let mut buf = B::from(SAMPLE);
        for line in 0..buf.line_count() {
            for col in [0, 1, 4] {
                buf.cursor_move(line, col);
                streaming_agrees_with_indexing(&buf);
            }
        }
    }

    /// And after the text has actually been changed.
    fn chars_from_agrees_after_editing<B: BufferTrait>() {
        let mut buf = B::from(SAMPLE);
        buf.cursor_move(1, 4);
        for c in "let x = 1;\n".chars() {
            buf.insert(c);
        }
        streaming_agrees_with_indexing(&buf);
        buf.cursor_move(2, 0);
        for _ in 0..5 {
            buf.delete();
        }
        streaming_agrees_with_indexing(&buf);
    }

    /// Reading from the start yields the whole text.
    ///
    /// Asserted against `to_string`, so the two ways out of a buffer are pinned
    /// to each other as well.
    fn chars_from_zero_is_the_whole_text<B: BufferTrait>() {
        let buf = B::from(SAMPLE);
        let streamed: String = buf.chars_from(0).collect();
        assert_eq!(streamed, SAMPLE);
        assert_eq!(streamed, buf.to_string());
    }

    fn chars_from_the_end_is_empty<B: BufferTrait>() {
        let buf = B::from(SAMPLE);
        assert_eq!(buf.chars_from(buf.len()).count(), 0);
        assert_eq!(buf.chars_from(buf.len() + 1).count(), 0);
        assert_eq!(buf.chars_from(usize::MAX).count(), 0, "and does not wrap");
    }

    fn an_empty_buffer_streams_nothing<B: BufferTrait>() {
        let buf = B::default();
        assert_eq!(buf.chars_from(0).count(), 0);
        assert_eq!(buf.chars_from(7).count(), 0);
    }

    /// Taking a few characters from a large buffer gives those characters.
    /// Not a timing assertion: a stream that collected eagerly would pass too,
    /// only slowly.
    fn chars_from_is_lazy<B: BufferTrait>() {
        let buf = B::from("abcdefghij".repeat(10_000).as_str());
        assert_eq!(buf.chars_from(5).next(), Some('f'));
        assert_eq!(buf.chars_from(5).take(3).collect::<String>(), "fgh");
    }

    fn is_empty_agrees_with_len<B: BufferTrait>() {
        let mut buf = B::default();
        assert!(buf.is_empty());
        assert_eq!(buf.len(), 0);
        buf.insert('x');
        assert!(!buf.is_empty());
        buf.clear();
        assert!(buf.is_empty(), "clearing leaves nothing behind");
        assert_eq!(buf.len(), 0);
    }

    // ----------------------------------------------------------------
    // Contract the rest of the editor already depends on
    // ----------------------------------------------------------------
    //
    // Each of these is a way an implementation could be right about UTF-8 and
    // wrong about what this editor means by a position.

    /// Positions are characters, not bytes: every offset in this editor --
    /// point, overlays, the scanner's checkpoints, `syntax-ppss` -- is a
    /// character index.
    fn positions_count_characters_not_bytes<B: BufferTrait>() {
        let buf = B::from("héllo");
        assert_eq!(buf.len(), 5, "five characters, six bytes");
        assert_eq!(buf.at(0), Some('h'));
        assert_eq!(buf.at(1), Some('é'));
        assert_eq!(buf.at(2), Some('l'));
        assert_eq!(buf.at(4), Some('o'));
        assert_eq!(buf.at(5), None);
    }

    fn a_buffer_round_trips_through_text<B: BufferTrait>() {
        assert_eq!(B::from(SAMPLE).to_string(), SAMPLE);
        assert_eq!(B::default().to_string(), "");
    }

    /// The two ways of naming a position agree, in both directions.
    fn offsets_and_line_columns_are_the_same_positions<B: BufferTrait>() {
        let buf = B::from(SAMPLE);
        for pos in 0..buf.len() {
            let (line, col) = buf.cursor_1d_to_2d(pos);
            assert_eq!(
                buf.cursor_2d_to_1d(line, col),
                pos,
                "offset {pos} became {line}:{col} and did not come back"
            );
        }
    }

    /// `get_lines` hands back the lines, and a trailing newline opens one --
    /// unlike `str::lines()`: a text ending in a newline has a position after
    /// it, where `point-max` is, and so a line.
    fn a_trailing_newline_opens_a_line<B: BufferTrait>() {
        let buf = B::from(SAMPLE);
        let shown: Vec<&str> = vec![
            "fn main() {",
            "    let s = \"héllo\";",
            "",
            "    // ✓ done",
            "}",
            "",
        ];
        assert_eq!(buf.line_count(), shown.len());
        assert_eq!(buf.get_lines(0, shown.len()), shown);
        assert_eq!(buf.get_lines(1, 3), shown[1..3].to_vec());

        let unterminated = B::from("a\nb");
        assert_eq!(unterminated.line_count(), 2, "and only a real one does");
    }

    /// `line_length` counts what `get_lines` hands back, on every line and
    /// past the last, before and after an edit moves the lines.
    fn line_length_agrees_with_the_lines<B: BufferTrait>() {
        let mut buf = B::from(SAMPLE);
        let check = |buf: &B| {
            for line in 0..buf.line_count() + 2 {
                let read = buf.get_lines(line, line + 1)[0].chars().count();
                assert_eq!(buf.line_length(line), read, "line {line}");
            }
        };
        check(&buf);
        buf.cursor_move(1, 5);
        buf.insert('\n');
        buf.insert('é');
        check(&buf);
        buf.cursor_move(3, 0);
        buf.delete();
        check(&buf);
    }

    /// Between any two positions, wherever the cursor is, a haystack holds the
    /// text and the character either side of it, as far as a regular
    /// expression looks, and says where each of them is.
    fn a_haystack_holds_the_text_and_the_character_either_side<B: BufferTrait>() {
        let chars: Vec<char> = SAMPLE.chars().collect();
        let len = chars.len();
        let mut buf = B::from(SAMPLE);
        for cursor in 0..=len {
            let (line, col) = buf.cursor_1d_to_2d(cursor);
            buf.cursor_move(line, col);
            for from in 0..=len {
                for to in from..=len {
                    let (first, last) = (from.saturating_sub(1), (to + 1).min(len));
                    buf.with_haystack(from, to, |text| {
                        let place = || format!("{from} to {to}, the cursor at {cursor}");
                        let bytes: Vec<usize> = (first..=last)
                            .map(|at| text.byte_of(at).unwrap_or_else(|| panic!("{}", place())))
                            .collect();
                        let held = &text.as_str()[bytes[0]..bytes[last - first]];
                        assert!(held.chars().eq(chars[first..last].iter().copied()));
                        for (at, &byte) in (first..=last).zip(&bytes) {
                            assert_eq!(text.char_of(byte), at, "{}", place());
                        }
                        assert_eq!(text.byte_of(len + 1), None);
                    });
                }
            }
        }
    }

    // ----------------------------------------------------------------
    // Against a model
    // ----------------------------------------------------------------

    /// The plainest text there is: its characters, and a cursor among them.
    struct Model {
        chars: Vec<char>,
        cursor: usize,
    }

    impl Model {
        fn lines(&self) -> Vec<String> {
            self.chars
                .iter()
                .collect::<String>()
                .split('\n')
                .map(str::to_string)
                .collect()
        }

        fn line_start(&self, line: usize) -> Option<usize> {
            if line == 0 {
                return Some(0);
            }
            self.chars
                .iter()
                .enumerate()
                .filter(|&(_, &c)| c == '\n')
                .nth(line - 1)
                .map(|(at, _)| at + 1)
        }

        fn to_2d(&self, pos: usize) -> (usize, usize) {
            let line = self.chars[..pos.min(self.chars.len())]
                .iter()
                .filter(|&&c| c == '\n')
                .count();
            (line, pos - self.line_start(line).unwrap_or(0))
        }

        fn to_1d(&self, line: usize, col: usize) -> usize {
            match self.line_start(line) {
                Some(start) => (start + col).min(start + self.lines()[line].chars().count()),
                None => self.chars.len(),
            }
        }
    }

    /// A small generator of numbers below a bound, the same at every run.
    fn numbers(mut seed: u64) -> impl FnMut(usize) -> usize {
        move |bound| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        }
    }

    /// Everything the trait answers, asked of B and of the model.
    fn agrees_with<B: BufferTrait>(
        buf: &mut B,
        model: &Model,
        next: &mut impl FnMut(usize) -> usize,
    ) {
        let text: String = model.chars.iter().collect();
        let len = model.chars.len();
        assert_eq!(buf.to_string(), text);
        assert_eq!(buf.len(), len);
        assert_eq!(buf.cursor_pos_1d(), model.cursor);
        assert_eq!(buf.cursor_pos(), model.to_2d(model.cursor));
        let lines = model.lines();
        assert_eq!(buf.line_count(), lines.len());
        assert_eq!(buf.get_lines(0, lines.len() + 2)[..lines.len()], lines[..]);
        for (line, shown) in lines.iter().enumerate() {
            assert_eq!(buf.line_length(line), shown.chars().count(), "line {line}");
        }
        assert_eq!(buf.utf8().as_str(), text);
        for _ in 0..60 {
            let pos = next(len + 2);
            assert_eq!(buf.at(pos), model.chars.get(pos).copied(), "at {pos}");
            let taken = next(80);
            let streamed: String = buf.chars_from(pos).take(taken).collect();
            let wanted: String = model.chars.iter().skip(pos).take(taken).collect();
            assert_eq!(streamed, wanted, "{taken} characters from {pos}");
            assert_eq!(buf.slice(pos, pos + taken), wanted, "the slice from {pos}");
            if pos <= len {
                let (line, col) = model.to_2d(pos);
                assert_eq!(buf.cursor_1d_to_2d(pos), (line, col), "offset {pos}");
                assert_eq!(buf.cursor_2d_to_1d(line, col), pos, "{line}:{col}");
                let utf8 = buf.utf8();
                let byte = text
                    .char_indices()
                    .nth(pos)
                    .map_or(text.len(), |(at, _)| at);
                assert_eq!(utf8.byte_of(pos), Some(byte), "the byte of {pos}");
                assert_eq!(utf8.char_of(byte), pos, "the character at byte {byte}");
            }
            let (line, col) = (next(lines.len() + 2), next(50));
            assert_eq!(
                buf.cursor_2d_to_1d(line, col),
                model.to_1d(line, col),
                "{line}:{col}"
            );
        }
        for c in ['a', '\n', 'é', '✓', '𝄞', 'z'] {
            let before = model.chars[..model.cursor].iter().rposition(|&x| x == c);
            assert_eq!(buf.find_backward(c), before, "{c:?} before point");
            let after = (model.cursor + 1..len).find(|&at| model.chars[at] == c);
            assert_eq!(buf.find_forward(c), after, "{c:?} after point");
            assert_eq!(
                buf.cursor_pos_1d(),
                model.cursor,
                "searching does not move point"
            );
        }
    }

    /// A long session of random edits and moves, checked against the model:
    /// long enough, and with enough characters of two, three and four bytes,
    /// to cross whatever an implementation keeps every so many characters or
    /// bytes, and the gap however it grows.
    fn a_random_session_agrees_with_a_model<B: BufferTrait>() {
        const ALPHABET: [char; 8] = ['a', 'b', ' ', '\n', 'é', '✓', '𝄞', '\t'];
        let mut next = numbers(0x2545_F491_4F6C_DD1D);
        let start: String = (0..3000).map(|_| ALPHABET[next(ALPHABET.len())]).collect();
        let mut buf = B::from(start.as_str());
        let mut model = Model {
            chars: start.chars().collect(),
            cursor: 0,
        };
        agrees_with(&mut buf, &model, &mut next);
        for step in 0..3000 {
            let insert = |buf: &mut B, model: &mut Model, c: char| {
                buf.insert(c);
                model.chars.insert(model.cursor, c);
                model.cursor += 1;
            };
            let delete = |buf: &mut B, model: &mut Model| {
                buf.delete();
                if model.cursor > 0 {
                    model.cursor -= 1;
                    model.chars.remove(model.cursor);
                }
            };
            match next(20) {
                0..=7 => insert(&mut buf, &mut model, ALPHABET[next(ALPHABET.len())]),
                8..=10 => delete(&mut buf, &mut model),
                11..=12 => {
                    let moved = buf.cursor_move_forward();
                    assert_eq!(moved, model.cursor < model.chars.len());
                    model.cursor += usize::from(moved);
                }
                13..=14 => {
                    let moved = buf.cursor_move_backward();
                    assert_eq!(moved, model.cursor > 0);
                    model.cursor -= usize::from(moved);
                }
                15..=17 => {
                    let (line, col) = (next(model.lines().len() + 2), next(60));
                    buf.cursor_move(line, col);
                    model.cursor = model.to_1d(line, col);
                }
                18 => {
                    for _ in 0..300 {
                        insert(&mut buf, &mut model, ALPHABET[next(ALPHABET.len())]);
                    }
                }
                _ => {
                    for _ in 0..300 {
                        delete(&mut buf, &mut model);
                    }
                }
            }
            assert_eq!(buf.cursor_pos_1d(), model.cursor, "step {step}");
            assert_eq!(buf.len(), model.chars.len(), "step {step}");
            if step % 100 == 0 {
                agrees_with(&mut buf, &model, &mut next);
            }
        }
        agrees_with(&mut buf, &model, &mut next);
        buf.clear();
        model = Model {
            chars: Vec::new(),
            cursor: 0,
        };
        agrees_with(&mut buf, &model, &mut next);
    }

    // ----------------------------------------------------------------
    // The implementations
    // ----------------------------------------------------------------

    /// One `#[test]` per property per implementation, so a failure names both.
    ///
    /// A second text representation is one more line at the bottom of this
    /// file, and it arrives already tested.
    macro_rules! conformance {
        ($module:ident, $buffer:ty) => {
            mod $module {
                use super::*;

                #[test]
                fn chars_from_agrees_with_at() {
                    super::chars_from_agrees_with_at::<$buffer>();
                }
                #[test]
                fn chars_from_agrees_wherever_point_is() {
                    super::chars_from_agrees_wherever_point_is::<$buffer>();
                }
                #[test]
                fn chars_from_agrees_after_editing() {
                    super::chars_from_agrees_after_editing::<$buffer>();
                }
                #[test]
                fn chars_from_zero_is_the_whole_text() {
                    super::chars_from_zero_is_the_whole_text::<$buffer>();
                }
                #[test]
                fn chars_from_the_end_is_empty() {
                    super::chars_from_the_end_is_empty::<$buffer>();
                }
                #[test]
                fn an_empty_buffer_streams_nothing() {
                    super::an_empty_buffer_streams_nothing::<$buffer>();
                }
                #[test]
                fn chars_from_is_lazy() {
                    super::chars_from_is_lazy::<$buffer>();
                }
                #[test]
                fn is_empty_agrees_with_len() {
                    super::is_empty_agrees_with_len::<$buffer>();
                }
                #[test]
                fn positions_count_characters_not_bytes() {
                    super::positions_count_characters_not_bytes::<$buffer>();
                }
                #[test]
                fn a_buffer_round_trips_through_text() {
                    super::a_buffer_round_trips_through_text::<$buffer>();
                }
                #[test]
                fn offsets_and_line_columns_are_the_same_positions() {
                    super::offsets_and_line_columns_are_the_same_positions::<$buffer>();
                }
                #[test]
                fn a_trailing_newline_opens_a_line() {
                    super::a_trailing_newline_opens_a_line::<$buffer>();
                }
                #[test]
                fn line_length_agrees_with_the_lines() {
                    super::line_length_agrees_with_the_lines::<$buffer>();
                }
                #[test]
                fn a_haystack_holds_the_text_and_the_character_either_side() {
                    super::a_haystack_holds_the_text_and_the_character_either_side::<$buffer>();
                }
                #[test]
                fn a_random_session_agrees_with_a_model() {
                    super::a_random_session_agrees_with_a_model::<$buffer>();
                }
            }
        };
    }

    conformance!(gap_buffer, GapBuffer);
    conformance!(utf8_gap_buffer, Utf8GapBuffer);
}
