//! The parser of a terminal's output: text in whole runs, characters cut
//! between two reads, C1 bytes, CAN and SUB, the parameters of CSI, OSC and
//! DCS strings and their limits; and the same events as `vte`, the parser of
//! Alacritty, on a megabyte of random bytes.
//!
//! Design: `doc/architettura-editor.typ, <term-parser>`.
#[cfg(test)]
mod tests {
    use crate::term::parser::{MAX_PARAMS, Params, Parser, Perform, STRING_LIMIT};

    /// One call of `Perform`, as it came.
    #[derive(Debug, Clone, PartialEq)]
    enum Event {
        Print(String),
        Execute(u8),
        Esc(Vec<u8>, u8),
        Csi(Vec<Vec<u16>>, Vec<u8>, u8),
        Osc(Vec<u8>, bool),
        Dcs(Vec<Vec<u16>>, Vec<u8>, u8, Vec<u8>),
    }
    use Event::*;

    fn groups(params: &Params) -> Vec<Vec<u16>> {
        params.iter().map(<[u16]>::to_vec).collect()
    }

    #[derive(Default)]
    struct Recorder(Vec<Event>);

    impl Perform for Recorder {
        fn print(&mut self, text: &str) {
            self.0.push(Print(text.to_string()));
        }
        fn execute(&mut self, control: u8) {
            self.0.push(Execute(control));
        }
        fn esc_dispatch(&mut self, intermediates: &[u8], final_byte: u8) {
            self.0.push(Esc(intermediates.to_vec(), final_byte));
        }
        fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8) {
            self.0
                .push(Csi(groups(params), intermediates.to_vec(), final_byte));
        }
        fn osc_dispatch(&mut self, data: &[u8], bell: bool) {
            self.0.push(Osc(data.to_vec(), bell));
        }
        fn dcs_dispatch(
            &mut self,
            params: &Params,
            intermediates: &[u8],
            final_byte: u8,
            data: &[u8],
        ) {
            self.0.push(Dcs(
                groups(params),
                intermediates.to_vec(),
                final_byte,
                data.to_vec(),
            ));
        }
    }

    /// Returns the calls one parser makes for READS, one after the other.
    fn calls(reads: &[&[u8]]) -> Vec<Event> {
        let (mut parser, mut recorder) = (Parser::default(), Recorder::default());
        for read in reads {
            parser.advance(read, &mut recorder);
        }
        recorder.0
    }

    /// Returns EVENTS with each run of `Print`s made one.
    fn merged(events: Vec<Event>) -> Vec<Event> {
        let mut out: Vec<Event> = Vec::new();
        for event in events {
            match (out.last_mut(), event) {
                (Some(Print(run)), Print(text)) => run.push_str(&text),
                (_, event) => out.push(event),
            }
        }
        out
    }

    /// Returns the events of BYTES read at once, with the prints merged.
    fn parse(bytes: &[u8]) -> Vec<Event> {
        merged(calls(&[bytes]))
    }

    fn print(text: &str) -> Event {
        Print(text.to_string())
    }

    fn csi(params: &[&[u16]], intermediates: &[u8], final_byte: u8) -> Event {
        Csi(
            params.iter().map(|p| p.to_vec()).collect(),
            intermediates.to_vec(),
            final_byte,
        )
    }

    #[test]
    fn term_parser_hands_the_text_between_two_controls_in_one_piece() {
        assert_eq!(
            calls(&["hello, wörld €\r\nnext".as_bytes()]),
            [
                print("hello, wörld €"),
                Execute(b'\r'),
                Execute(b'\n'),
                print("next")
            ]
        );
        assert_eq!(
            calls(&[b"a\x1b[1mb"]),
            [print("a"), csi(&[&[1]], b"", b'm'), print("b")]
        );
    }

    #[test]
    fn term_parser_gives_the_same_events_wherever_a_read_is_cut() {
        let bytes = "a€b𝄞c é\x1b[38:2::1:2:3;1m\x1b]0;tïtle\x07\x1bP$qm\x1b\\ü".as_bytes();
        let whole = parse(bytes);
        assert_eq!(
            whole,
            [
                print("a€b𝄞c é"),
                csi(&[&[38, 2, 0, 1, 2, 3], &[1]], b"", b'm'),
                Osc("0;tïtle".as_bytes().to_vec(), true),
                Dcs(vec![vec![0]], b"$".to_vec(), b'q', b"m".to_vec()),
                Esc(vec![], b'\\'),
                print("ü"),
            ]
        );
        for cut in 0..=bytes.len() {
            let (first, second) = bytes.split_at(cut);
            assert_eq!(merged(calls(&[first, second])), whole, "cut at {cut}");
        }
        let one_at_a_time: Vec<&[u8]> = bytes.chunks(1).collect();
        assert_eq!(merged(calls(&one_at_a_time)), whole);
    }

    #[test]
    fn term_parser_shows_an_invalid_byte_as_a_replacement_character() {
        assert_eq!(parse(b"a\xffb"), [print("a\u{FFFD}b")]);
        // A character cut short by a control, rather than by the read.
        assert_eq!(
            parse(b"\xe2\x82\nx"),
            [print("\u{FFFD}"), Execute(b'\n'), print("x")]
        );
        assert_eq!(
            parse(b"\xe2\x82\x1b7"),
            [print("\u{FFFD}"), Esc(vec![], b'7')]
        );
        // Cut short by the read, then by what the next read brought.
        assert_eq!(merged(calls(&[b"\xe2\x82", b"x"])), [print("\u{FFFD}x")]);
        // One for each broken piece, however long.
        assert_eq!(parse(b"\xc2A\xf0\x9f\x98!"), [print("\u{FFFD}A\u{FFFD}!")]);
    }

    #[test]
    fn term_parser_takes_c1_bytes_for_neither_controls_nor_text() {
        // CSI of 8 bits, and NEL: alone, and written in UTF-8.
        assert_eq!(parse(b"\x9b31m"), [print("31m")]);
        assert_eq!(parse(b"a\xc2\x9b31m\xc2\x85b"), [print("a31mb")]);
        assert_eq!(merged(calls(&[b"a\xc2", b"\x85b"])), [print("ab")]);
        // Inside a sequence, they are skipped.
        assert_eq!(parse(b"\x1b[\x9b1m"), [csi(&[&[1]], b"", b'm')]);
        // 0x9C, ST in 8 bits, does not end a DCS: it is data.
        assert_eq!(
            parse(b"\x1bPq#\x9cx\x1b\\"),
            [
                Dcs(vec![vec![0]], vec![], b'q', b"#\x9cx".to_vec()),
                Esc(vec![], b'\\')
            ]
        );
        // A character as `°` starts with the same byte as they do.
        assert_eq!(parse("20°C".as_bytes()), [print("20°C")]);
    }

    #[test]
    fn term_parser_ignores_del() {
        assert_eq!(
            parse(b"a\x7fb\x1b[1\x7fm"),
            [print("ab"), csi(&[&[1]], b"", b'm')]
        );
    }

    #[test]
    fn term_parser_reads_a_missing_csi_parameter_as_zero() {
        assert_eq!(parse(b"\x1b[m"), [csi(&[&[0]], b"", b'm')]);
        assert_eq!(parse(b"\x1b[;5H"), [csi(&[&[0], &[5]], b"", b'H')]);
        assert_eq!(parse(b"\x1b[99999X"), [csi(&[&[65535]], b"", b'X')]);
    }

    #[test]
    fn term_parser_keeps_csi_subparameters_with_their_parameter() {
        assert_eq!(
            parse(b"\x1b[0;38:2::10:20:30;4:3;1m"),
            [csi(
                &[&[0], &[38, 2, 0, 10, 20, 30], &[4, 3], &[1]],
                b"",
                b'm'
            )]
        );
    }

    #[test]
    fn term_parser_collects_private_markers_and_intermediates() {
        assert_eq!(parse(b"\x1b[?1049h"), [csi(&[&[1049]], b"?", b'h')]);
        assert_eq!(parse(b"\x1b[>c"), [csi(&[&[0]], b">", b'c')]);
        assert_eq!(parse(b"\x1b[2 q"), [csi(&[&[2]], b" ", b'q')]);
        assert_eq!(parse(b"\x1b[?2026$p"), [csi(&[&[2026]], b"?$", b'p')]);
    }

    #[test]
    fn term_parser_carries_out_a_control_inside_a_csi_where_it_is() {
        assert_eq!(
            parse(b"\x1b[1\n;2H"),
            [Execute(b'\n'), csi(&[&[1], &[2]], b"", b'H')]
        );
    }

    #[test]
    fn term_parser_drops_a_sequence_with_too_many_parameters_or_intermediates() {
        let most = format!("\x1b[{}m", vec!["1"; MAX_PARAMS].join(";"));
        assert_eq!(parse(most.as_bytes()).len(), 1);
        let too_many = format!("\x1b[{}mx", vec!["1"; MAX_PARAMS + 1].join(";"));
        assert_eq!(parse(too_many.as_bytes()), [print("x")]);
        let sub_too_many = format!("\x1b[38{}mx", ":1".repeat(MAX_PARAMS));
        assert_eq!(parse(sub_too_many.as_bytes()), [print("x")]);
        assert_eq!(parse(b"\x1b[1 !\"qx"), [print("x")]);
        assert_eq!(parse(b"\x1b( !Bx"), [print("x")]);
    }

    #[test]
    fn term_parser_reads_a_malformed_csi_to_its_end_and_drops_it() {
        assert_eq!(parse(b"\x1b[1?2mx"), [print("x")]);
        assert_eq!(parse(b"\x1b[1 2mx"), [print("x")]);
    }

    #[test]
    fn term_parser_dispatches_esc_with_and_without_intermediates() {
        assert_eq!(
            parse(b"\x1b7\x1b(0\x1b#8\x1bc"),
            [
                Esc(vec![], b'7'),
                Esc(b"(".to_vec(), b'0'),
                Esc(b"#".to_vec(), b'8'),
                Esc(vec![], b'c')
            ]
        );
    }

    #[test]
    fn term_parser_ends_an_osc_at_bel_or_at_st() {
        assert_eq!(parse(b"\x1b]0;title\x07"), [Osc(b"0;title".to_vec(), true)]);
        assert_eq!(
            parse(b"\x1b]8;;http://a/b;c\x1b\\link"),
            [
                Osc(b"8;;http://a/b;c".to_vec(), false),
                Esc(vec![], b'\\'),
                print("link")
            ]
        );
        // The controls in it are dropped; UTF-8 is kept as bytes.
        assert_eq!(
            parse("\x1b]2;a\nb€\x07".as_bytes()),
            [Osc("2;ab€".as_bytes().to_vec(), true)]
        );
    }

    #[test]
    fn term_parser_drops_a_string_longer_than_the_limit() {
        let mut long = b"\x1b]52;c;".to_vec();
        long.resize(long.len() + STRING_LIMIT, b'A');
        long.extend_from_slice(b"\x07x");
        assert_eq!(parse(&long), [print("x")]);
        let mut long = b"\x1bPq".to_vec();
        long.resize(long.len() + STRING_LIMIT + 1, b'#');
        long.extend_from_slice(b"\x1b\\x");
        assert_eq!(parse(&long), [Esc(vec![], b'\\'), print("x")]);
        // At the limit, it is whole.
        let mut most = b"\x1b]".to_vec();
        most.resize(most.len() + STRING_LIMIT, b'A');
        most.push(0x07);
        assert_eq!(parse(&most), [Osc(vec![b'A'; STRING_LIMIT], true)]);
    }

    #[test]
    fn term_parser_hands_a_dcs_with_its_header_and_data() {
        assert_eq!(
            parse(b"\x1bP1;2+q544e\x1b\\"),
            [
                Dcs(
                    vec![vec![1], vec![2]],
                    b"+".to_vec(),
                    b'q',
                    b"544e".to_vec()
                ),
                Esc(vec![], b'\\')
            ]
        );
        // Controls in the header are ignored; in the data they are data.
        assert_eq!(
            parse(b"\x1bP\n$qa\nb\x1b\\"),
            [
                Dcs(vec![vec![0]], b"$".to_vec(), b'q', b"a\nb".to_vec()),
                Esc(vec![], b'\\')
            ]
        );
        // A malformed header is read to the end of the string, and dropped.
        assert_eq!(
            parse(b"\x1bP1?2qdata\x1b\\x"),
            [Esc(vec![], b'\\'), print("x")]
        );
    }

    #[test]
    fn term_parser_reads_sos_pm_and_apc_and_drops_them() {
        assert_eq!(
            parse(b"\x1bXa\x1b\\\x1b^b\x07\x1b\\\x1b_c\x1b\\x"),
            [
                Esc(vec![], b'\\'),
                Esc(vec![], b'\\'),
                Esc(vec![], b'\\'),
                print("x")
            ]
        );
    }

    #[test]
    fn term_parser_lets_can_and_sub_cancel_any_sequence_or_string() {
        for cancel in [0x18, 0x1a] {
            for start in [
                &b"\x1b"[..],
                b"\x1b(",
                b"\x1b[31",
                b"\x1b[?",
                b"\x1b[1?",
                b"\x1b]0;title",
                b"\x1bP$",
                b"\x1bP$qm",
                b"\x1b_apc",
            ] {
                let mut bytes = start.to_vec();
                bytes.push(cancel);
                bytes.extend_from_slice(b"m\x07");
                assert_eq!(
                    parse(&bytes),
                    [Execute(cancel), print("m"), Execute(0x07)],
                    "{start:?} cancelled by {cancel:#x}"
                );
            }
        }
    }

    /// The same calls as `Recorder`, from `vte`.
    #[derive(Default)]
    struct VteRecorder {
        events: Vec<Event>,
        /// The DCS being read, and whether `vte` marked it to be ignored.
        dcs: Option<(Event, bool)>,
    }

    impl vte::Perform for VteRecorder {
        fn print(&mut self, c: char) {
            self.events.push(Print(c.to_string()));
        }
        fn execute(&mut self, byte: u8) {
            self.events.push(Execute(byte));
        }
        fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
            if !ignore {
                self.events.push(Esc(intermediates.to_vec(), byte));
            }
        }
        fn csi_dispatch(
            &mut self,
            params: &vte::Params,
            intermediates: &[u8],
            ignore: bool,
            action: char,
        ) {
            if !ignore {
                let params = params.iter().map(<[u16]>::to_vec).collect();
                self.events
                    .push(Csi(params, intermediates.to_vec(), action as u8));
            }
        }
        fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
            self.events.push(Osc(params.join(&b';'), bell_terminated));
        }
        fn hook(&mut self, params: &vte::Params, intermediates: &[u8], ignore: bool, action: char) {
            let params = params.iter().map(<[u16]>::to_vec).collect();
            let dcs = Dcs(params, intermediates.to_vec(), action as u8, Vec::new());
            self.dcs = Some((dcs, ignore));
        }
        fn put(&mut self, byte: u8) {
            if let Some((Dcs(_, _, _, data), _)) = &mut self.dcs {
                data.push(byte);
            }
        }
        fn unhook(&mut self) {
            if let Some((dcs, false)) = self.dcs.take() {
                self.events.push(dcs);
            }
        }
    }

    /// A xorshift generator: the same bytes on every run, without a crate.
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    /// Returns LEN random bytes, one in four from the bytes sequences are
    /// made of, so that the sequences are many and long.
    ///
    /// CAN, SUB and 0x9C are left out. Where they end a string the two
    /// parsers differ by decision -- `vte` dispatches an OSC or a DCS cut
    /// short by CAN or SUB, and ends a DCS at 0x9C -- and after an ESC the
    /// events alone cannot tell the cases apart. The tests above cover them.
    fn random_bytes(random: &mut Random, len: usize) -> Vec<u8> {
        const SEQUENCES: &[u8] =
            b"\x1b\x1b\x1b\x1b[[]]PX^_;;::0123456789?>< !$\"#(\x07\x07\\mHhqp\r\n\x08\xc2\xe2\x82\xac\x7f";
        let mut bytes = Vec::with_capacity(len);
        while bytes.len() < len {
            let value = random.next();
            let byte = if value % 4 == 0 {
                SEQUENCES[(value >> 8) as usize % SEQUENCES.len()]
            } else {
                (value >> 16) as u8
            };
            if !matches!(byte, 0x18 | 0x1a | 0x9c) {
                bytes.push(byte);
            }
        }
        bytes
    }

    /// Returns EVENTS of this parser as `vte` gives them where the two differ
    /// by decision: an OSC split at `;` into at most 16 parameters, the rest
    /// lost, and a DCS without its bytes of 8 bits.
    fn as_vte_gives_them(events: Vec<Event>) -> Vec<Event> {
        events
            .into_iter()
            .map(|event| match event {
                Osc(data, bell) => {
                    let fields: Vec<&[u8]> = data.split(|&byte| byte == b';').take(16).collect();
                    Osc(fields.join(&b';'), bell)
                }
                Dcs(params, intermediates, final_byte, data) => {
                    let data = data.into_iter().filter(|&byte| byte < 0x80).collect();
                    Dcs(params, intermediates, final_byte, data)
                }
                event => event,
            })
            .collect()
    }

    /// Returns EVENTS of `vte` without what this parser leaves out by
    /// decision: DEL as a character, and the C1 controls.
    fn as_this_parser_gives_them(events: Vec<Event>) -> Vec<Event> {
        events
            .into_iter()
            .filter(|event| !matches!(event, Print(c) if c == "\x7f"))
            .filter(|event| !matches!(event, Execute(0x80..)))
            .collect()
    }

    #[test]
    fn term_parser_gives_the_events_of_vte_on_a_megabyte_of_random_bytes() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        let bytes = random_bytes(&mut random, 1 << 20);

        let mut theirs = VteRecorder::default();
        vte::Parser::new().advance(&mut theirs, &bytes);
        let theirs = merged(as_this_parser_gives_them(theirs.events));

        // This parser reads them in pieces, as a pipe would bring them.
        let (mut parser, mut ours) = (Parser::default(), Recorder::default());
        let mut at = 0;
        while at < bytes.len() {
            let end = (at + 1 + random.next() as usize % 97).min(bytes.len());
            parser.advance(&bytes[at..end], &mut ours);
            at = end;
        }
        let ours = merged(as_vte_gives_them(ours.0));

        assert!(theirs.len() > 100_000, "too few events: {}", theirs.len());
        let first_difference =
            (0..ours.len().max(theirs.len())).find(|&n| ours.get(n) != theirs.get(n));
        if let Some(at) = first_difference {
            let from = at.saturating_sub(3);
            panic!(
                "event {at} differs\nours:   {:?}\ntheirs: {:?}",
                &ours[from..(at + 3).min(ours.len())],
                &theirs[from..(at + 3).min(theirs.len())]
            );
        }
    }

    /// Counts what it is handed, and keeps nothing.
    struct Count(usize);

    impl Perform for Count {
        fn print(&mut self, text: &str) {
            self.0 += text.len();
        }
        fn execute(&mut self, _: u8) {
            self.0 += 1;
        }
        fn esc_dispatch(&mut self, _: &[u8], _: u8) {}
        fn csi_dispatch(&mut self, _: &Params, _: &[u8], _: u8) {}
        fn osc_dispatch(&mut self, _: &[u8], _: bool) {}
        fn dcs_dispatch(&mut self, _: &Params, _: &[u8], _: u8, _: &[u8]) {}
    }

    #[test]
    #[ignore = "a measure: cargo test --release -p rsedit_core term_parser_measures -- --ignored --nocapture"]
    fn term_parser_measures_its_speed_on_plain_text() {
        let line = "The quick brown fox jumps over the lazy dog: 0123456789, àèìòù.\r\n";
        let text = line.repeat((64 << 20) / line.len()).into_bytes();
        let (mut parser, mut count) = (Parser::default(), Count(0));
        let start = std::time::Instant::now();
        for read in text.chunks(64 << 10) {
            parser.advance(read, &mut count);
        }
        let seconds = start.elapsed().as_secs_f64();
        assert_eq!(count.0, text.len());
        println!(
            "term parser: {:.0} MB/s of plain text",
            text.len() as f64 / seconds / 1e6
        );
    }
}
