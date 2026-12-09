//! `wire/`: every field and every type of frame comes back as it went, and a
//! frame cut short, too long or of an unknown type is an error.
//!
//! Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
#[cfg(test)]
mod tests {
    use crate::wire::{
        ERROR_KINDS, Failure, FileTime, Frame, FrameKind, HEADER, Hello, Install, Kind, MAX_FRAME,
        Names, Op, PROTOCOL, Reader, WireError, Writer, read_frame, write_frame,
    };
    use std::io;
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    /// Returns what F writes.
    fn written(f: impl FnOnce(&mut Writer)) -> Vec<u8> {
        let mut w = Writer::new();
        f(&mut w);
        w.into_bytes()
    }

    #[test]
    fn every_integer_and_flag_comes_back_as_it_went() {
        let bytes = written(|w| {
            w.u8(0xab)
                .u16(0xbeef)
                .u32(u32::MAX)
                .u64(u64::MAX - 1)
                .i32(i32::MIN)
                .i64(-1)
                .bool(true)
                .bool(false)
                .count(7);
        });
        assert_eq!(bytes.len(), 1 + 2 + 4 + 8 + 4 + 8 + 1 + 1 + 4);
        assert_eq!(&bytes[1..3], &[0xef, 0xbe], "little-endian");
        let mut r = Reader::new(&bytes);
        assert_eq!(r.u8().unwrap(), 0xab);
        assert_eq!(r.u16().unwrap(), 0xbeef);
        assert_eq!(r.u32().unwrap(), u32::MAX);
        assert_eq!(r.u64().unwrap(), u64::MAX - 1);
        assert_eq!(r.i32().unwrap(), i32::MIN);
        assert_eq!(r.i64().unwrap(), -1);
        assert!(r.bool().unwrap());
        assert!(!r.bool().unwrap());
        // A count over the bytes that follow is refused: none follow here.
        assert!(matches!(r.count(), Err(WireError::Invalid(_))));
    }

    #[test]
    fn bytes_text_and_paths_come_back_as_they_went() {
        let raw = [0u8, 0xff, 0x80, b'\n'];
        let path = PathBuf::from("/home/ü/progetto/main.rs");
        let bytes = written(|w| {
            w.bytes(&raw).bytes(&[]).text("città ✓").text("").path(&path);
        });
        let mut r = Reader::new(&bytes);
        assert_eq!(r.bytes().unwrap(), raw);
        assert_eq!(r.bytes().unwrap(), b"");
        assert_eq!(r.text().unwrap(), "città ✓");
        assert_eq!(r.text().unwrap(), "");
        assert_eq!(r.path().unwrap(), path);
        r.finish().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_unix_path_that_is_not_utf8_comes_back_byte_for_byte() {
        use std::os::unix::ffi::OsStrExt;
        let path = PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/caf\xe9"));
        let bytes = written(|w| {
            w.path(&path);
        });
        assert_eq!(Reader::new(&bytes).path().unwrap(), path);
    }

    #[test]
    fn a_stamp_comes_back_with_its_instant_or_without_one() {
        let instants = [
            None,
            FileTime::new(0, 0),
            FileTime::new(1_700_000_000, 123_456_789),
            FileTime::new(-86_401, 999_999_999),
            FileTime::new(-5, 0),
        ];
        for (len, modified) in instants.into_iter().enumerate() {
            let bytes = written(|w| {
                w.stamp(len as u64 * 1000, modified);
            });
            assert_eq!(bytes.len(), 8 + 4 + 8, "a stamp has a fixed width");
            let mut r = Reader::new(&bytes);
            assert_eq!(r.stamp().unwrap(), (len as u64 * 1000, modified));
            r.finish().unwrap();
        }
    }

    /// What broke every remote save from Windows: an instant kept as this
    /// system's clock holds it, in tenths of a microsecond there, went back
    /// to the agent without its last two digits, and was another stamp.
    #[test]
    fn a_stamp_read_is_written_back_byte_for_byte_to_the_nanosecond() {
        let bytes = written(|w| {
            w.i64(1_765_000_000).u32(123_456_789).u64(8);
        });
        let (len, modified) = Reader::new(&bytes).stamp().unwrap();
        let kept = crate::buffer::FileStamp { modified, len };
        let again = written(|w| {
            w.stamp(kept.len, kept.modified);
        });
        assert_eq!(again, bytes);
    }

    #[test]
    fn an_instant_of_this_system_is_split_into_seconds_and_nanoseconds_after_them() {
        // Tenths of a microsecond, which every system's clock holds.
        let cases = [
            (UNIX_EPOCH, FileTime::new(0, 0)),
            (
                UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_700),
                FileTime::new(1_700_000_000, 123_456_700),
            ),
            (
                UNIX_EPOCH - Duration::new(86_400, 100),
                FileTime::new(-86_401, 999_999_900),
            ),
            (UNIX_EPOCH - Duration::from_secs(5), FileTime::new(-5, 0)),
        ];
        for (instant, expected) in cases {
            assert_eq!(Some(FileTime::from(instant)), expected, "{instant:?}");
        }
        assert_eq!(FileTime::new(0, 1_000_000_000), None);
    }

    #[test]
    fn a_stamp_with_more_nanoseconds_than_a_second_is_refused() {
        let bytes = written(|w| {
            w.i64(0).u32(1_000_000_000).u64(0);
        });
        assert!(matches!(
            Reader::new(&bytes).stamp(),
            Err(WireError::Invalid(_))
        ));
    }

    #[test]
    fn every_kind_of_error_comes_back_with_its_code_and_message() {
        for (index, kind) in ERROR_KINDS.into_iter().enumerate() {
            let failure = Failure {
                kind,
                code: (index % 2 == 0).then_some(index as i32 + 1),
                message: format!("failure {index}"),
            };
            let bytes = written(|w| {
                w.failure(&failure);
            });
            assert_eq!(Reader::new(&bytes).failure().unwrap(), failure);
        }
        let error = io::Error::from_raw_os_error(2);
        let failure = Failure::from(&error);
        assert_eq!(failure.code, Some(2));
        let bytes = written(|w| {
            w.failure(&failure);
        });
        let back = io::Error::from(Reader::new(&bytes).failure().unwrap());
        assert_eq!(back.kind(), error.kind());
        assert_eq!(back.to_string(), error.to_string());
    }

    #[test]
    fn an_error_kind_from_a_newer_process_is_read_as_other() {
        let bytes = written(|w| {
            w.u8(ERROR_KINDS.len() as u8).i32(0).text("new");
        });
        let failure = Reader::new(&bytes).failure().unwrap();
        assert_eq!(failure.kind, io::ErrorKind::Other);
        assert_eq!(failure.code, None);
    }

    #[test]
    fn a_field_cut_short_or_out_of_range_is_an_error() {
        let bytes = written(|w| {
            w.u32(10).u8(1);
        });
        assert!(matches!(
            Reader::new(&bytes).bytes(),
            Err(WireError::Truncated)
        ));
        assert!(matches!(Reader::new(&[1, 2]).u32(), Err(WireError::Truncated)));
        assert!(matches!(Reader::new(&[2]).bool(), Err(WireError::Invalid(_))));
        let bytes = written(|w| {
            w.bytes(&[0xff, 0xfe]);
        });
        assert!(matches!(
            Reader::new(&bytes).text(),
            Err(WireError::Invalid(_))
        ));
        assert!(matches!(
            Reader::new(&[0]).finish(),
            Err(WireError::Invalid(_))
        ));
    }

    #[test]
    fn every_type_of_frame_comes_back_as_it_went() {
        let mut stream = Vec::new();
        for (number, kind) in Kind::ALL.into_iter().enumerate() {
            let frame = Frame {
                kind,
                number: number as u32 * 1000,
                body: vec![number as u8; number],
            };
            write_frame(&mut stream, &frame).unwrap();
        }
        let mut input = stream.as_slice();
        for (number, kind) in Kind::ALL.into_iter().enumerate() {
            let frame = read_frame::<Kind>(&mut input).unwrap().unwrap();
            assert_eq!(frame.kind, kind);
            assert_eq!(frame.number, number as u32 * 1000);
            assert_eq!(frame.body, vec![number as u8; number]);
        }
        assert!(read_frame::<Kind>(&mut input).unwrap().is_none(), "the end");
    }

    #[test]
    fn every_operation_comes_back_by_its_code() {
        for op in Op::ALL {
            assert_eq!(Op::from_code(op.code()), Some(op));
        }
        assert_eq!(Op::from_code(Op::ALL.len() as u8), None);
    }

    #[test]
    fn a_frame_cut_short_is_an_error() {
        let mut stream = Vec::new();
        let frame = Frame {
            kind: Kind::Reply,
            number: 3,
            body: b"abcdef".to_vec(),
        };
        write_frame(&mut stream, &frame).unwrap();
        for cut in 1..stream.len() {
            let mut input = &stream[..cut];
            assert!(
                matches!(read_frame::<Kind>(&mut input), Err(WireError::Truncated)),
                "a frame cut after {cut} bytes"
            );
        }
        assert!(read_frame::<Kind>(&mut &b""[..]).unwrap().is_none());
    }

    #[test]
    fn a_frame_over_max_frame_is_an_error_both_ways() {
        let mut header = Vec::new();
        header.extend_from_slice(&(MAX_FRAME as u32 + 1).to_le_bytes());
        header.push(Kind::Data.code());
        header.extend_from_slice(&1u32.to_le_bytes());
        assert_eq!(header.len(), HEADER);
        // Only the header: the length is refused before the content is read.
        assert!(matches!(
            read_frame::<Kind>(&mut header.as_slice()),
            Err(WireError::TooLong(len)) if len == MAX_FRAME + 1
        ));

        let mut out = Vec::new();
        let too_long = Frame {
            kind: Kind::Data,
            number: 1,
            body: vec![0; MAX_FRAME + 1],
        };
        assert!(matches!(
            write_frame(&mut out, &too_long),
            Err(WireError::TooLong(_))
        ));
        assert!(out.is_empty(), "nothing is written of a frame refused");

        let longest = Frame {
            body: vec![7; MAX_FRAME],
            ..too_long
        };
        write_frame(&mut out, &longest).unwrap();
        assert_eq!(read_frame::<Kind>(&mut out.as_slice()).unwrap(), Some(longest));
    }

    #[test]
    fn a_frame_of_an_unknown_type_is_an_error() {
        let mut stream = Vec::new();
        stream.extend_from_slice(&0u32.to_le_bytes());
        stream.push(200);
        stream.extend_from_slice(&0u32.to_le_bytes());
        assert!(matches!(
            read_frame::<Kind>(&mut stream.as_slice()),
            Err(WireError::UnknownKind(200))
        ));
        assert_eq!(Kind::from_code(0), None);
    }

    fn hello() -> Hello {
        Hello {
            protocol: PROTOCOL,
            version: "0.9.0".into(),
            hash: "c0ffee".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            host: "vm".into(),
            user: "leo".into(),
            home: "/home/leo".into(),
            shell: "/bin/bash".into(),
            path: b"/usr/bin:/bin".to_vec(),
            names: Names::Windows,
        }
    }

    #[test]
    fn the_hello_and_install_come_back_as_they_went() {
        let bytes = written(|w| hello().write(w));
        let mut r = Reader::new(&bytes);
        assert_eq!(Hello::read(&mut r).unwrap(), hello());
        r.finish().unwrap();

        let install = Install {
            length: 1_500_000,
            hash: "beef".into(),
        };
        let bytes = written(|w| install.write(w));
        let mut r = Reader::new(&bytes);
        assert_eq!(Install::read(&mut r).unwrap(), install);
        r.finish().unwrap();
    }

    /// The hello and `Install` are what a newer editor speaks to an older
    /// agent: their bytes are pinned here, and a change to them fails.
    #[test]
    fn the_hello_and_install_keep_their_bytes() {
        assert_eq!(
            [Kind::Hello, Kind::Request, Kind::Part, Kind::Fail].map(Kind::code),
            [1, 2, 3, 5]
        );
        assert_eq!(Op::Install.code(), 0);

        let hello = Hello {
            protocol: 1,
            version: "v".into(),
            hash: "h".into(),
            os: "o".into(),
            arch: "a".into(),
            host: "n".into(),
            user: "u".into(),
            home: "/".into(),
            shell: "s".into(),
            path: b"p".to_vec(),
            names: Names::Windows,
        };
        let mut expected = vec![1, 0, 0, 0];
        for field in [b'v', b'h', b'o', b'a', b'n', b'u', b'/', b's', b'p'] {
            expected.extend_from_slice(&[1, 0, 0, 0, field]);
        }
        expected.push(1);
        assert_eq!(written(|w| hello.write(w)), expected);

        let request = written(|w| {
            w.u8(Op::Install.code());
            Install {
                length: 0x0102,
                hash: "h".into(),
            }
            .write(w);
        });
        assert_eq!(request, [0, 2, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, b'h']);
    }

    /// An agent from before the kind of names wrote none: its host has POSIX
    /// names, and a kind the protocol does not have is an error.
    #[test]
    fn a_hello_without_the_kind_of_names_is_of_a_posix_host() {
        let old = Hello {
            names: Names::Posix,
            ..hello()
        };
        let mut bytes = written(|w| hello().write(w));
        bytes.pop();
        assert_eq!(Hello::read(&mut Reader::new(&bytes)).unwrap(), old);
        bytes.push(7);
        assert!(matches!(
            Hello::read(&mut Reader::new(&bytes)),
            Err(WireError::Invalid(_))
        ));
    }
}
