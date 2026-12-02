//! The agent, served in a thread on two pipes and driven by a client written
//! with `wire/`: its hello, a file written and read back, a write refused for
//! a file changed since, `Stat`, a listing, and a `Ping` that overtakes a long
//! read.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
#[cfg(test)]
mod tests {
    use crate::serve_agent;
    use crate::wire::{
        FileKind, Frame, Hello, Kind, Op, PROTOCOL, Reader, Status, Writer, read_frame, write_frame,
    };
    use std::io::PipeWriter;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    /// How long the agent may take to answer, at most: the first hello of
    /// the run waits for the hash of this test's executable.
    const DEADLINE: Duration = Duration::from_secs(120);

    /// The pieces a long answer comes in, at most.
    const PIECE: usize = 16 * 1024;

    /// A directory of this test's own, removed when it goes.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rsedit-agent-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creating the sandbox");
            Sandbox(dir)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An agent served in a thread, and the editor's ends of its pipes: what
    /// it writes is read by a thread of its own and handed over here.
    struct Client {
        input: Option<PipeWriter>,
        frames: Receiver<Frame<Kind>>,
        served: Receiver<std::io::Result<()>>,
        hello: Hello,
        next: u32,
    }

    impl Client {
        /// Starts an agent, and reads its hello.
        fn start() -> Client {
            let (agent_in, input) = std::io::pipe().expect("a pipe");
            let (mut output, agent_out) = std::io::pipe().expect("a pipe");
            let (done, served) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = done.send(serve_agent(agent_in, agent_out));
            });
            let (sender, frames) = mpsc::channel();
            std::thread::spawn(move || {
                while let Ok(Some(frame)) = read_frame::<Kind>(&mut output) {
                    if sender.send(frame).is_err() {
                        return;
                    }
                }
            });
            let mut client = Client {
                input: Some(input),
                frames,
                served,
                hello: Hello::default(),
                next: 1,
            };
            let hello = client.raw_frame();
            assert_eq!((hello.kind, hello.number), (Kind::Hello, 0));
            let mut r = Reader::new(&hello.body);
            client.hello = Hello::read(&mut r).expect("a hello");
            r.finish().expect("nothing after the hello");
            client
        }

        fn send(&mut self, frame: Frame<Kind>) {
            let input = self.input.as_mut().expect("the agent's input is open");
            write_frame(input, &frame).expect("writing to the agent");
        }

        /// Sends a request for OP, its arguments written by ARGUMENTS, and
        /// returns its number.
        fn request(&mut self, op: Op, arguments: impl FnOnce(&mut Writer)) -> u32 {
            let number = self.next;
            self.next += 1;
            let mut w = Writer::new();
            w.u8(op.code());
            arguments(&mut w);
            self.send(Frame {
                kind: Kind::Request,
                number,
                body: w.into_bytes(),
            });
            number
        }

        /// Returns the next frame the agent writes, its own `Ping`s too.
        fn raw_frame(&self) -> Frame<Kind> {
            self.frames
                .recv_timeout(DEADLINE)
                .expect("the agent answers in time")
        }

        /// Returns the next frame the agent writes, answering its `Ping`s on
        /// the way, as the editor does.
        fn frame(&mut self) -> Frame<Kind> {
            loop {
                let frame = self.raw_frame();
                if frame.kind != Kind::Ping {
                    return frame;
                }
                self.pong(frame);
            }
        }

        fn pong(&mut self, ping: Frame<Kind>) {
            self.send(Frame {
                kind: Kind::Pong,
                ..ping
            });
        }

        /// Returns the frames of the answer to the request NUMBER, up to its
        /// `Reply` or `Fail`.
        fn answer(&mut self, number: u32) -> Vec<Frame<Kind>> {
            let mut frames = Vec::new();
            loop {
                let frame = self.frame();
                assert_eq!(
                    frame.number, number,
                    "a frame of another request: {frame:?}"
                );
                let last = matches!(frame.kind, Kind::Reply | Kind::Fail);
                frames.push(frame);
                if last {
                    return frames;
                }
            }
        }

        /// Returns the content of the single `Reply` to the request NUMBER.
        fn reply(&mut self, number: u32) -> Vec<u8> {
            let mut answer = self.answer(number);
            assert_eq!(answer.len(), 1, "one frame: {answer:?}");
            let frame = answer.remove(0);
            assert_eq!(frame.kind, Kind::Reply, "{frame:?}");
            frame.body
        }

        /// Writes CONTENTS over PATH through the agent, if its stamp is
        /// EXPECTED, in `Part`s of a piece each; returns the reply.
        fn write(
            &mut self,
            path: &Path,
            contents: &[u8],
            expected: Option<(u64, Option<std::time::SystemTime>)>,
        ) -> Vec<u8> {
            let number = self.request(Op::Write, |w| {
                w.path(path).bool(expected.is_some());
                if let Some((len, modified)) = expected {
                    w.stamp(len, modified);
                }
                w.u64(contents.len() as u64);
            });
            for piece in contents.chunks(PIECE) {
                self.send(Frame {
                    kind: Kind::Part,
                    number,
                    body: piece.to_vec(),
                });
            }
            self.reply(number)
        }

        /// Closes the agent's input, and returns how it ended.
        fn close(mut self) -> std::io::Result<()> {
            self.input = None;
            self.served
                .recv_timeout(DEADLINE)
                .expect("the agent ends when its input does")
        }
    }

    /// Returns the 64-bit FNV-1a hash of BYTES.
    fn fnv1a(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    }

    #[test]
    fn the_agent_says_who_it_is_first_and_ends_with_its_input() {
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c, "the published vector");
        let client = Client::start();
        let hello = client.hello.clone();
        assert_eq!(hello.protocol, PROTOCOL);
        assert_eq!(hello.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(hello.os, std::env::consts::OS);
        assert_eq!(hello.arch, std::env::consts::ARCH);
        let executable = std::fs::read(std::env::current_exe().expect("this executable"))
            .expect("reading this executable");
        assert_eq!(hello.hash, format!("{:016x}", fnv1a(&executable)));
        assert!(!hello.shell.as_os_str().is_empty());
        #[cfg(unix)]
        assert!(!hello.host.is_empty(), "the machine has a name");
        client.close().expect("the agent ends cleanly");
    }

    #[test]
    fn a_file_written_through_the_agent_reads_back_with_its_stamp() {
        let sandbox = Sandbox::new("write-read");
        let path = sandbox.path("notes.txt");
        let contents: Vec<u8> = (0..40_000u32).map(|n| (n % 251) as u8).collect();
        let mut client = Client::start();

        let reply = client.write(&path, &contents, None);
        let mut r = Reader::new(&reply);
        assert_eq!(r.u8().unwrap(), 0, "written");
        let stamp = r.stamp().unwrap();
        r.finish().unwrap();
        assert_eq!(stamp.0, contents.len() as u64);
        assert_eq!(std::fs::read(&path).unwrap(), contents);

        let number = client.request(Op::Read, |w| {
            w.path(&path).u64(u64::MAX);
        });
        let answer = client.answer(number);
        let (end, parts) = answer.split_last().unwrap();
        assert_eq!((end.kind, end.body.len()), (Kind::Reply, 0));
        assert!(parts.iter().all(|part| part.kind == Kind::Part));
        let mut r = Reader::new(&parts[0].body);
        assert_eq!(r.stamp().unwrap(), stamp, "the stamp the write gave");
        let pieces = &parts[1..];
        assert!(pieces.iter().all(|piece| piece.body.len() <= PIECE));
        assert_eq!(pieces.concat_bodies(), contents);

        let number = client.request(Op::Read, |w| {
            w.path(&path).u64(100);
        });
        let answer = client.answer(number);
        assert_eq!(answer.len(), 1, "refused before a byte: {answer:?}");
        let failure = Reader::new(&answer[0].body).failure().unwrap();
        assert_eq!(failure.kind, std::io::ErrorKind::FileTooLarge);
        client.close().unwrap();
    }

    /// The bodies of some frames, one after the other.
    trait Bodies {
        fn concat_bodies(&self) -> Vec<u8>;
    }

    impl Bodies for [Frame<Kind>] {
        fn concat_bodies(&self) -> Vec<u8> {
            self.iter().flat_map(|frame| frame.body.clone()).collect()
        }
    }

    #[test]
    fn a_write_over_a_file_changed_since_is_refused_with_the_stamp_found() {
        let sandbox = Sandbox::new("conflict");
        let path = sandbox.path("shared.txt");
        let mut client = Client::start();
        let reply = client.write(&path, b"mine", None);
        let mut r = Reader::new(&reply);
        assert_eq!(r.u8().unwrap(), 0);
        let read = r.stamp().unwrap();

        std::fs::write(&path, b"theirs, and longer").unwrap();
        let reply = client.write(&path, b"mine again", Some(read));
        let mut r = Reader::new(&reply);
        assert_eq!(r.u8().unwrap(), 1, "a conflict");
        assert!(r.bool().unwrap(), "with a file found");
        assert_eq!(r.stamp().unwrap().0, 18, "the stamp of the file found");
        r.finish().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs, and longer");

        std::fs::remove_file(&path).unwrap();
        let reply = client.write(&path, b"mine", Some(read));
        let mut r = Reader::new(&reply);
        assert_eq!(r.u8().unwrap(), 1, "a conflict");
        assert!(!r.bool().unwrap(), "with no file found");
        assert!(!path.exists(), "nothing written");
        client.close().unwrap();
    }

    #[test]
    fn stat_and_stat_many_say_what_is_at_each_path() {
        let sandbox = Sandbox::new("stat");
        let file = sandbox.path("b.txt");
        std::fs::write(&file, b"abc").unwrap();
        let mut client = Client::start();

        let number = client.request(Op::Stat, |w| {
            w.path(&file);
        });
        let reply = client.reply(number);
        let mut r = Reader::new(&reply);
        let status = Status::read_found(&mut r).unwrap().unwrap().unwrap();
        assert_eq!((status.kind, status.len), (FileKind::File, 3));
        assert_eq!(
            status.modified,
            std::fs::metadata(&file).unwrap().modified().ok()
        );

        let missing = sandbox.path("missing");
        let number = client.request(Op::StatMany, |w| {
            w.count(3).path(&missing).path(&sandbox.0).path(&file);
        });
        let reply = client.reply(number);
        let mut r = Reader::new(&reply);
        assert_eq!(r.count().unwrap(), 3);
        assert_eq!(Status::read_found(&mut r).unwrap(), Ok(None));
        let found = Status::read_found(&mut r).unwrap().unwrap().unwrap();
        assert_eq!(found.kind, FileKind::Directory);
        assert_eq!(Status::read_found(&mut r).unwrap(), Ok(Some(status)));
        r.finish().unwrap();
        client.close().unwrap();
    }

    #[test]
    fn a_listing_names_each_entry_with_its_kind_stamp_and_permissions() {
        let sandbox = Sandbox::new("list");
        std::fs::create_dir(sandbox.path("a")).unwrap();
        std::fs::write(sandbox.path("b.txt"), b"abc").unwrap();
        let mut expected = vec![
            ("a".to_string(), FileKind::Directory),
            ("b.txt".to_string(), FileKind::File),
        ];
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o640);
            std::fs::set_permissions(sandbox.path("b.txt"), mode).unwrap();
            std::os::unix::fs::symlink("b.txt", sandbox.path("c")).unwrap();
            expected.push(("c".to_string(), FileKind::Link));
        }
        let mut client = Client::start();

        let number = client.request(Op::List, |w| {
            w.path(&sandbox.0);
        });
        let answer = client.answer(number);
        let (end, parts) = answer.split_last().unwrap();
        assert_eq!(end.kind, Kind::Reply);
        let mut listed = Vec::new();
        for part in parts {
            assert_eq!(part.kind, Kind::Part);
            let mut r = Reader::new(&part.body);
            while r.remaining() > 0 {
                let name = r.path().unwrap();
                listed.push((name, Status::read(&mut r).unwrap()));
            }
        }
        let kinds: Vec<(String, FileKind)> = listed
            .iter()
            .map(|(name, status)| (name.to_string_lossy().into_owned(), status.kind))
            .collect();
        assert_eq!(kinds, expected);
        let (_, file) = &listed[1];
        assert_eq!(file.len, 3);
        #[cfg(unix)]
        assert_eq!(file.mode, 0o640);

        let number = client.request(Op::List, |w| {
            w.path(&sandbox.path("missing"));
        });
        let answer = client.answer(number);
        assert_eq!(answer.len(), 1);
        assert_eq!(answer[0].kind, Kind::Fail);
        let failure = Reader::new(&answer[0].body).failure().unwrap();
        assert_eq!(failure.kind, std::io::ErrorKind::NotFound);
        client.close().unwrap();
    }

    #[test]
    fn a_ping_in_the_middle_of_a_long_read_comes_back_before_its_end() {
        const SIZE: usize = 8 << 20;
        let sandbox = Sandbox::new("ping");
        let path = sandbox.path("large.bin");
        let contents: Vec<u8> = (0..SIZE).map(|n| (n % 253) as u8).collect();
        std::fs::write(&path, &contents).unwrap();
        let mut client = Client::start();

        let number = client.request(Op::Read, |w| {
            w.path(&path).u64(u64::MAX);
        });
        let stamp = client.raw_frame();
        assert_eq!((stamp.kind, stamp.number), (Kind::Part, number));
        client.send(Frame {
            kind: Kind::Ping,
            number: 77,
            body: b"now".to_vec(),
        });
        // The agent's own pings are held, so that its window stays shut and
        // only what it lets go reaches the pipe before the pong.
        let mut held = Vec::new();
        let mut before = Vec::new();
        loop {
            let frame = client.raw_frame();
            match frame.kind {
                Kind::Pong => {
                    assert_eq!((frame.number, frame.body.as_slice()), (77, &b"now"[..]));
                    break;
                }
                Kind::Ping => held.push(frame),
                Kind::Part => before.extend(frame.body),
                _ => panic!("the read ended before the pong: {frame:?}"),
            }
        }
        assert!(
            before.len() < SIZE / 8,
            "{} bytes of the read before the pong",
            before.len()
        );

        for ping in held {
            client.pong(ping);
        }
        let answer = client.answer(number);
        let (end, parts) = answer.split_last().unwrap();
        assert_eq!(end.kind, Kind::Reply);
        before.extend(parts.concat_bodies());
        assert!(before == contents, "every byte, in order");
        client.close().unwrap();
    }
}
