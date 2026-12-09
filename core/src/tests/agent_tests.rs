//! The agent, served in a thread on two pipes and driven by a client written
//! with `wire/`: its hello, a file written and read back, a write refused for
//! a file changed since, `Stat`, a listing, a `Ping` that overtakes a long
//! read; deleting, renaming, copying, making a directory, a climb, an index
//! under a .gitignore, a search that finds what the local one finds, a walk
//! stopped by its `Cancel`; on Unix, a process that prints and reads, one
//! held by its window, `Signal`, `Stop`, and the end of the input that ends
//! a process started before; on Windows, `cmd /C`, and `Stop` that kills
//! where `Signal` does not reach; the environment written for the login shell
//! and read back, the programs of a `PATH`, files watched, and the older
//! versions of the agent taken away beside it.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
#[cfg(test)]
mod tests {
    use crate::agent::environment::read_env;
    use crate::host::disk;
    use crate::host::local::{self, Rules};
    use crate::text::search::{Found, Pattern};
    use crate::wire::{
        FileKind, FileTime, Frame, Hello, Kind, Op, PROTOCOL, Reader, Status, Writer, read_frame,
        write_frame,
    };
    use crate::{print_env, serve_agent};
    use std::collections::{HashMap, HashSet};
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
            expected: Option<(u64, Option<FileTime>)>,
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

    /// The save that an editor on Windows could never make: the file's
    /// instant has nanoseconds that are not tenths of a microsecond, as on
    /// Linux, and the stamp the read gave, kept as the editor keeps it, has
    /// to be the stamp the write is asked to find.
    #[test]
    fn a_write_with_the_stamp_its_read_gave_goes_through_to_the_nanosecond() {
        let sandbox = Sandbox::new("nanoseconds");
        let path = sandbox.path("fine.txt");
        std::fs::write(&path, b"original").unwrap();
        let instant = std::time::UNIX_EPOCH + Duration::new(1_765_000_000, 123_456_789);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(instant)
            .unwrap();
        let mut client = Client::start();

        let number = client.request(Op::Read, |w| {
            w.path(&path).u64(u64::MAX);
        });
        let answer = client.answer(number);
        let (len, modified) = Reader::new(&answer[0].body).stamp().unwrap();
        let read = crate::buffer::FileStamp { modified, len };
        assert_eq!(
            read.modified,
            Some(FileTime::from(
                std::fs::metadata(&path).unwrap().modified().unwrap()
            )),
            "the instant the file has, to the nanosecond its system keeps"
        );

        let reply = client.write(&path, b"edited", Some((read.len, read.modified)));
        assert_eq!(Reader::new(&reply).u8().unwrap(), 0, "written, no conflict");
        assert_eq!(std::fs::read(&path).unwrap(), b"edited");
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
            std::fs::metadata(&file)
                .unwrap()
                .modified()
                .ok()
                .map(FileTime::from)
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

    /// Returns PATH as the text the operations on names take.
    fn text(path: &Path) -> &str {
        path.to_str().expect("a sandbox named in UTF-8")
    }

    /// Returns the kind of the failure in the single frame of ANSWER.
    fn failure(answer: &[Frame<Kind>]) -> std::io::ErrorKind {
        assert_eq!(answer.len(), 1, "{answer:?}");
        assert_eq!(answer[0].kind, Kind::Fail, "{answer:?}");
        Reader::new(&answer[0].body).failure().unwrap().kind
    }

    /// Returns the texts in the `Part`s of ANSWER, and the content of its
    /// `Reply`; NAMES, the most names a `Part` may hold.
    fn names(answer: &[Frame<Kind>], names: usize) -> (Vec<String>, Vec<u8>) {
        let (end, parts) = answer.split_last().unwrap();
        assert_eq!(end.kind, Kind::Reply, "{end:?}");
        let mut found = Vec::new();
        for part in parts {
            assert_eq!(part.kind, Kind::Part);
            assert!(part.body.len() < PIECE + 4096, "a piece at most");
            let mut r = Reader::new(&part.body);
            let mut here = 0;
            while r.remaining() > 0 {
                found.push(r.text().unwrap());
                here += 1;
            }
            assert!(here <= names, "{here} names in a part");
        }
        (found, end.body.clone())
    }

    /// Returns what writes the arguments of a `Rename` of FROM to TO, or of
    /// a `Copy` when RECURSIVE is given.
    fn moving<'a>(
        from: &'a Path,
        to: &'a Path,
        recursive: Option<bool>,
    ) -> impl Fn(&mut Writer) + 'a {
        move |w| {
            w.text(text(from)).text(text(to));
            if let Some(recursive) = recursive {
                w.bool(recursive);
            }
        }
    }

    #[test]
    fn delete_rename_copy_and_make_dir_answer_as_their_primitives_do() {
        let sandbox = Sandbox::new("primitives");
        let (a, c, d) = (sandbox.path("a"), sandbox.path("c"), sandbox.path("d"));
        let deep = a.join("b");
        let mut client = Client::start();
        let mut ask = |op: Op, arguments: &dyn Fn(&mut Writer)| {
            let number = client.request(op, arguments);
            client.answer(number)
        };

        let answer = ask(Op::MakeDir, &|w| {
            w.text(text(&deep)).bool(false);
        });
        assert_eq!(failure(&answer), std::io::ErrorKind::NotFound);
        let answer = ask(Op::MakeDir, &|w| {
            w.text(text(&deep)).bool(true);
        });
        assert_eq!((answer[0].kind, answer[0].body.len()), (Kind::Reply, 0));
        assert!(deep.is_dir(), "made with its parent");
        std::fs::write(deep.join("f.txt"), b"x").unwrap();

        let into = deep.join("in");
        assert_eq!(ask(Op::Copy, &moving(&a, &c, Some(false)))[0].body, [2]);
        assert_eq!(ask(Op::Copy, &moving(&a, &into, Some(true)))[0].body, [3]);
        assert_eq!(ask(Op::Copy, &moving(&a, &c, Some(true)))[0].body, [0]);
        assert_eq!(std::fs::read(c.join("b/f.txt")).unwrap(), b"x");

        assert_eq!(
            ask(Op::Rename, &moving(&a, &c, None))[0].body,
            [1],
            "c is there"
        );
        assert_eq!(
            ask(Op::Rename, &moving(&a, &d, None))[0].body,
            [0],
            "renamed"
        );
        assert!(!a.exists() && d.join("b/f.txt").exists());

        let answer = ask(Op::Delete, &|w| {
            w.text(text(&d)).bool(false);
        });
        assert_eq!(answer[0].kind, Kind::Fail, "not empty: {answer:?}");
        let answer = ask(Op::Delete, &|w| {
            w.text(text(&d)).bool(true);
        });
        assert_eq!((answer[0].kind, answer[0].body.len()), (Kind::Reply, 0));
        assert!(!d.exists(), "deleted with what it held");
        client.close().unwrap();
    }

    #[test]
    fn locate_answers_the_whole_climb_in_one_reply() {
        const MARK: &str = "rsedit-locate-mark";
        let sandbox = Sandbox::new("locate");
        let start = sandbox.path("a/b/c");
        std::fs::create_dir_all(&start).unwrap();
        std::fs::write(sandbox.path(MARK), b"").unwrap();
        std::fs::write(sandbox.path("a").join(MARK), b"").unwrap();
        let mut client = Client::start();
        let mut climb = |names: &[&str], topmost: bool| {
            let number = client.request(Op::Locate, |w| {
                w.path(&start).count(names.len());
                for name in names {
                    w.text(name);
                }
                w.bool(topmost);
            });
            let reply = client.reply(number);
            let mut r = Reader::new(&reply);
            let found = r.bool().unwrap().then(|| r.path().unwrap());
            r.finish().unwrap();
            found
        };

        let nearest = climb(&["rsedit-locate-none", MARK], false);
        assert_eq!(nearest, Some(sandbox.path("a")));
        assert_eq!(climb(&[MARK], true), Some(sandbox.0.clone()), "the highest");
        assert_eq!(climb(&["rsedit-locate-none"], false), None);
        client.close().unwrap();
    }

    #[test]
    fn an_index_keeps_what_a_gitignore_keeps_as_the_local_walk_does() {
        let sandbox = Sandbox::new("index");
        for (name, contents) in [
            (".gitignore", "*.log\nbuild/\n"),
            ("a.txt", "a"),
            ("b.log", "b"),
            ("build/x.txt", "x"),
            ("sub/.gitignore", "secret.txt\n"),
            ("sub/c.txt", "c"),
            ("sub/d.log", "d"),
            ("sub/secret.txt", "s"),
        ] {
            let path = sandbox.path(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        let mut client = Client::start();
        let mut index = |root: &Path, rules: &Rules| {
            let number = client.request(Op::Index, |w| {
                w.path(root).count(rules.exclude.len());
                for line in &rules.exclude {
                    w.text(line);
                }
                w.count(rules.ignore_files.len());
                for name in &rules.ignore_files {
                    w.text(name);
                }
                w.u64(rules.limit as u64);
            });
            let (mut found, ending) = names(&client.answer(number), 512);
            found.sort();
            (found, ending)
        };
        let local = |rules: &Rules| -> Vec<String> {
            let (found, _) = local::walk(&sandbox.0, rules, &|| true, &mut |_| {});
            found.iter().map(|name| name.to_string()).collect()
        };

        let mut rules = Rules {
            exclude: vec![],
            ignore_files: vec![".gitignore".into()],
            limit: 1000,
        };
        let (found, ending) = index(&sandbox.0, &rules);
        assert_eq!(ending, [0], "complete");
        assert_eq!(found, local(&rules));
        assert!(found.contains(&"a.txt".to_string()) && found.contains(&"sub/c.txt".to_string()));
        for left_out in ["b.log", "build/x.txt", "sub/d.log", "sub/secret.txt"] {
            assert!(
                !found.contains(&left_out.to_string()),
                "{left_out}: {found:?}"
            );
        }

        rules.limit = 2;
        let (found, ending) = index(&sandbox.0, &rules);
        assert_eq!(ending, [1], "at its limit");
        assert_eq!(found, local(&rules));
        let (found, ending) = index(&sandbox.path("a.txt"), &rules);
        assert_eq!((found.len(), ending), (0, vec![3]), "not a directory");
        client.close().unwrap();
    }

    /// What the editor's search of a tree finds under ROOT, as
    /// `TreeSearch::run` finds it: every file the walk gives, read as it
    /// reads them, scanned until MATCHES are found.
    fn local_grep(
        root: &Path,
        pattern: &Pattern,
        prune: &HashSet<String>,
        matches: usize,
    ) -> (Vec<(String, Found)>, bool) {
        let (paths, mut stopped) = local::walk_files(root, prune, &[], 1000, &|| true);
        let mut found = Vec::new();
        for relative in paths {
            if found.len() >= matches {
                stopped = true;
                break;
            }
            let Some(text) = local::file_text(&root.join(&relative)) else {
                continue;
            };
            let scan = pattern.scan(&text, matches - found.len());
            stopped |= scan.truncated;
            found.extend(scan.found.into_iter().map(|one| (relative.clone(), one)));
        }
        (found, stopped)
    }

    #[test]
    fn a_grep_through_the_agent_finds_what_the_local_search_finds() {
        let sandbox = Sandbox::new("grep");
        for (name, contents) in [
            ("src/main.rs", &b"fn main() {\n    let total = add(1, 2);\n    println!(\"{total} {TOTAL}\");\n}\n"[..]),
            ("src/deep/lib.rs", b"pub fn Add(a: i32) -> i32 { a }\n// adds to the total\n"),
            ("notes.txt", b"caf\xe9 total\n"),
            ("data.bin", b"total\0\0\0add"),
            ("target/out.rs", b"total add"),
        ] {
            let path = sandbox.path(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        let prune: HashSet<String> = ["target".to_string()].into();
        let source = "(t)otal|(a)dd";
        let pattern = Pattern::new(source, true, true).unwrap();
        let mut client = Client::start();
        let mut grep = |pattern: &str, matches: u64| {
            let number = client.request(Op::Grep, |w| {
                w.path(&sandbox.0).text(pattern).bool(true).bool(true);
                w.count(1).text("target").u64(1000).u64(matches);
            });
            client.answer(number)
        };
        let read = |answer: &[Frame<Kind>]| {
            let (end, parts) = answer.split_last().unwrap();
            assert_eq!(end.kind, Kind::Reply, "{end:?}");
            let mut found = Vec::new();
            for part in parts {
                assert_eq!(part.kind, Kind::Part);
                let mut r = Reader::new(&part.body);
                while r.remaining() > 0 {
                    let relative = r.text().unwrap();
                    let mut number = || r.u64().unwrap() as usize;
                    let (start, end, line, column) = (number(), number(), number(), number());
                    let line_text = r.text().unwrap();
                    let groups = (0..r.count().unwrap())
                        .map(|_| r.bool().unwrap().then(|| r.text().unwrap()))
                        .collect();
                    let one = Found {
                        start,
                        end,
                        line,
                        column,
                        line_text,
                        groups,
                    };
                    found.push((relative, one));
                }
            }
            let mut r = Reader::new(&end.body);
            let stopped = r.bool().unwrap();
            r.finish().unwrap();
            (found, stopped)
        };

        let everything = read(&grep(source, 10_000));
        assert_eq!(everything, local_grep(&sandbox.0, &pattern, &prune, 10_000));
        assert!(!everything.1, "nothing stopped it");
        let files: HashSet<&str> = everything.0.iter().map(|(file, _)| file.as_str()).collect();
        assert_eq!(
            files.len(),
            3,
            "the binary and the pruned skipped: {files:?}"
        );
        let cafe = everything
            .0
            .iter()
            .find(|(_, one)| one.line_text.starts_with("caf"));
        assert_eq!(
            cafe.unwrap().1.line_text,
            "café total",
            "read as find-file reads it"
        );
        assert!(
            everything
                .0
                .iter()
                .any(|(_, one)| one.groups.contains(&None))
        );

        let three = read(&grep(source, 3));
        assert_eq!(three, local_grep(&sandbox.0, &pattern, &prune, 3));
        assert_eq!((three.0.len(), three.1), (3, true), "stopped at its limit");

        assert_eq!(failure(&grep("", 10)), std::io::ErrorKind::InvalidInput);
        client.close().unwrap();
    }

    #[test]
    fn a_cancelled_walk_ends_at_the_next_directory() {
        /// The threads of the agent's pool.
        const THREADS: usize = 4;
        let sandbox = Sandbox::new("cancel");
        for directory in 0..40 {
            let here = sandbox.path(&format!("d{directory:02}"));
            std::fs::create_dir_all(&here).unwrap();
            for file in 0..20 {
                std::fs::write(here.join(format!("f{file:02}.txt")), b"").unwrap();
            }
            std::fs::write(here.join("skip.log"), b"").unwrap();
        }
        std::fs::create_dir(sandbox.path("pruned")).unwrap();
        std::fs::write(sandbox.path("pruned/f.txt"), b"").unwrap();
        let large = sandbox.path("large.bin");
        std::fs::write(&large, vec![7u8; 2 << 20]).unwrap();
        let prune: HashSet<String> = ["pruned".to_string()].into();
        let suffixes = vec![".log".to_string()];
        let mut client = Client::start();
        let walk = |w: &mut Writer| {
            w.path(&sandbox.0)
                .count(1)
                .text("pruned")
                .count(1)
                .text(".log");
            w.u64(100_000);
        };

        let number = client.request(Op::Walk, walk);
        let (found, ending) = names(&client.answer(number), 512);
        let (local, _) = local::walk_files(&sandbox.0, &prune, &suffixes, 100_000, &|| true);
        assert_eq!(found, local, "the same walk");
        assert_eq!((found.len(), ending), (801, vec![0]), "every file");

        // A long read for each thread of the pool, held by the window that
        // the pongs not yet sent keep shut: the walk waits behind them until
        // its `Cancel` is read.
        let reads: Vec<u32> = (0..THREADS)
            .map(|_| {
                client.request(Op::Read, |w| {
                    w.path(&large).u64(u64::MAX);
                })
            })
            .collect();
        let number = client.request(Op::Walk, walk);
        client.send(Frame {
            kind: Kind::Cancel,
            number,
            body: Vec::new(),
        });
        let mut answers: HashMap<u32, Vec<Frame<Kind>>> = HashMap::new();
        let mut ended = 0;
        while ended < THREADS + 1 {
            let frame = client.frame();
            assert!(reads.contains(&frame.number) || frame.number == number);
            ended += usize::from(matches!(frame.kind, Kind::Reply | Kind::Fail));
            answers.entry(frame.number).or_default().push(frame);
        }
        assert_eq!(
            names(&answers[&number], 512),
            (vec![], vec![1]),
            "stopped first"
        );
        for read in reads {
            assert_eq!(answers[&read].last().unwrap().kind, Kind::Reply);
        }
        client.close().unwrap();
    }

    /// The window of a channel of a process, at the start.
    #[cfg(unix)]
    const WINDOW: usize = 256 * 1024;

    /// Starts PROGRAM with ARGUMENTS in DIRECTORY through the agent, given
    /// `RSEDIT_AGENT_TEST`, its errors apart, in a group or a SESSION of its
    /// own; returns its number.
    fn spawn(
        client: &mut Client,
        directory: &Path,
        program: &str,
        arguments: &[&str],
        session: bool,
    ) -> u32 {
        let number = client.request(Op::Spawn, |w| {
            w.text(program).count(arguments.len());
            for argument in arguments {
                w.text(argument);
            }
            w.text(text(directory))
                .count(2)
                .text("RSEDIT_AGENT_TEST")
                .bool(true)
                .text("given")
                .text("HOME")
                .bool(false);
            w.bool(false).bool(session);
        });
        let reply = client.reply(number);
        let mut r = Reader::new(&reply);
        let process = r.u32().expect("the process's number");
        r.finish().expect("nothing after it");
        process
    }

    /// What the process of a number says: the bytes of its output and of its
    /// errors, the channels it ended, what it granted on its input, and its
    /// `Exit`, as a `u8` and an `i32`.
    #[derive(Default)]
    struct Said {
        process: u32,
        output: Vec<u8>,
        errors: Vec<u8>,
        ended: Vec<u32>,
        granted: u64,
        exit: Option<(u8, i32)>,
    }

    impl Said {
        fn of(process: u32) -> Said {
            Said {
                process,
                ..Said::default()
            }
        }

        /// Takes FRAME, one of the process's.
        fn take(&mut self, frame: Frame<Kind>) {
            let mut r = Reader::new(&frame.body);
            match (frame.kind, frame.number.wrapping_sub(self.process)) {
                (Kind::Data, 1) => self.output.extend(&frame.body),
                (Kind::Data, 2) => self.errors.extend(&frame.body),
                (Kind::Eof, channel @ 1..=2) => self.ended.push(channel),
                (Kind::Window, 0) => self.granted += r.u64().unwrap(),
                (Kind::Exit, 0) => {
                    assert_eq!(self.ended.len(), 2, "both outputs end before the exit");
                    self.exit = Some((r.u8().unwrap(), r.i32().unwrap()));
                }
                _ => panic!("not a frame of process {}: {frame:?}", self.process),
            }
        }

        /// Takes the frames of the process until UNTIL holds.
        fn until(&mut self, client: &mut Client, until: impl Fn(&Said) -> bool) {
            while !until(self) {
                self.take(client.frame());
            }
        }

        /// Returns the content of the `Reply` to the request NUMBER, taking
        /// what the process says meanwhile.
        fn reply(&mut self, client: &mut Client, number: u32) -> Vec<u8> {
            loop {
                let frame = client.frame();
                if frame.number == number && frame.kind == Kind::Reply {
                    return frame.body;
                }
                self.take(frame);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_process_through_the_agent_prints_reads_and_exits_with_its_code() {
        let sandbox = Sandbox::new("process");
        let mut client = Client::start();
        let script = r#"pwd -P; echo "$RSEDIT_AGENT_TEST${HOME-none}"; read line; echo "got $line"; echo oops >&2; exit 3"#;
        let process = spawn(&mut client, &sandbox.0, "sh", &["-c", script], false);
        for frame in [(Kind::Data, b"world\n".to_vec()), (Kind::Eof, Vec::new())] {
            client.send(Frame {
                kind: frame.0,
                number: process,
                body: frame.1,
            });
        }

        let mut said = Said::of(process);
        said.until(&mut client, |said| said.exit.is_some() && said.granted == 6);
        let here = sandbox.0.canonicalize().unwrap();
        assert_eq!(
            String::from_utf8(said.output).unwrap(),
            format!("{}\ngivennone\ngot world\n", here.display()),
            "its directory, its variables, its input"
        );
        assert_eq!(said.errors, b"oops\n");
        assert_eq!(said.exit, Some((0, 3)));
        client.close().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_prints_more_than_its_window_waits_for_the_client_to_grant() {
        const SIZE: usize = 7 * 64 * 1024;
        let mut client = Client::start();
        let arguments = ["if=/dev/zero", "bs=65536", "count=7"];
        let process = spawn(&mut client, &std::env::temp_dir(), "dd", &arguments, false);

        let mut said = Said::of(process);
        said.until(&mut client, |said| said.output.len() >= WINDOW);
        assert_eq!(said.output.len(), WINDOW, "not a byte past the window");
        // What is left is more than a pipe holds: the program waits on its
        // pipe, and a `KILL` now ends it before it has written it all.
        let number = client.request(Op::Signal, |w| {
            w.u32(process).u8(4);
        });
        assert_eq!(said.reply(&mut client, number), [1], "sent");
        client.send(Frame {
            kind: Kind::Window,
            number: process + 1,
            body: {
                let mut w = Writer::new();
                w.u64(SIZE as u64);
                w.into_bytes()
            },
        });
        said.until(&mut client, |said| said.exit.is_some());
        assert!(said.output.len() < SIZE, "{} bytes", said.output.len());
        assert_eq!(said.exit, Some((1, 9)), "killed while it waited");
        client.close().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_signal_reaches_the_process_which_handles_it() {
        let mut client = Client::start();
        let script =
            r#"trap 'echo interrupted; exit 7' INT; echo ready; while :; do sleep 1; done"#;
        let process = spawn(
            &mut client,
            &std::env::temp_dir(),
            "sh",
            &["-c", script],
            false,
        );
        let mut said = Said::of(process);
        said.until(&mut client, |said| said.output.ends_with(b"\n"));

        let number = client.request(Op::Signal, |w| {
            w.u32(process).u8(0);
        });
        assert_eq!(said.reply(&mut client, number), [1], "sent");
        said.until(&mut client, |said| said.exit.is_some());
        assert_eq!(said.output, b"ready\ninterrupted\n");
        assert_eq!(said.exit, Some((0, 7)));
        let number = client.request(Op::Signal, |w| {
            w.u32(process).u8(0);
        });
        assert_eq!(client.reply(number), [0], "nothing to send it to");
        client.close().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_shell_command_on_windows_runs_under_cmd_c_and_exits_with_its_code() {
        let mut client = Client::start();
        let process = spawn(
            &mut client,
            &std::env::temp_dir(),
            "cmd",
            &["/C", "echo %RSEDIT_AGENT_TEST%& exit 3"],
            false,
        );
        let mut said = Said::of(process);
        said.until(&mut client, |said| said.exit.is_some());
        assert_eq!(said.output, b"given\r\n");
        assert_eq!(said.exit, Some((0, 3)));
        client.close().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_an_interrupt_is_not_sent_and_stop_kills_at_once() {
        let mut client = Client::start();
        // Held by `set /p`, which waits for a line of its input.
        let process = spawn(
            &mut client,
            &std::env::temp_dir(),
            "cmd",
            &["/C", "echo ready& set /p line="],
            false,
        );
        let mut said = Said::of(process);
        said.until(&mut client, |said| said.output.ends_with(b"\n"));

        let number = client.request(Op::Signal, |w| {
            w.u32(process).u8(0);
        });
        assert_eq!(said.reply(&mut client, number), [0], "no INT on Windows");
        let number = client.request(Op::Stop, |w| {
            w.u32(process);
        });
        assert_eq!(said.reply(&mut client, number), b"");
        said.until(&mut client, |said| said.exit.is_some());
        assert_eq!(said.exit, Some((0, 1)), "killed, with the code 1");
        client.close().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn stop_kills_after_the_grace_a_process_that_ignores_term() {
        let mut client = Client::start();
        let script = r#"trap '' TERM; echo ready; while :; do sleep 1; done"#;
        let process = spawn(
            &mut client,
            &std::env::temp_dir(),
            "sh",
            &["-c", script],
            false,
        );
        let mut said = Said::of(process);
        said.until(&mut client, |said| said.output.ends_with(b"\n"));

        let number = client.request(Op::Stop, |w| {
            w.u32(process);
        });
        assert_eq!(said.reply(&mut client, number), b"");
        said.until(&mut client, |said| said.exit.is_some());
        assert_eq!(said.exit, Some((1, 9)), "the KILL after the TERM");
        client.close().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_end_of_the_input_kills_a_process_started_before() {
        let mut client = Client::start();
        let script = "echo $$; exec sleep 1000";
        let process = spawn(
            &mut client,
            &std::env::temp_dir(),
            "sh",
            &["-c", script],
            true,
        );
        let mut said = Said::of(process);
        said.until(&mut client, |said| said.output.ends_with(b"\n"));
        let pid = String::from_utf8(said.output).unwrap();

        client.close().unwrap();
        let there = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("kill -0 {} 2>/dev/null", pid.trim()))
            .status()
            .unwrap();
        assert!(!there.success(), "the sleep {} is gone", pid.trim());
    }

    #[test]
    fn print_env_reads_back_as_the_environment_it_wrote() {
        // Another test may change the environment meanwhile: the comparison
        // counts only when it stayed the same around the printing.
        loop {
            let before: Vec<_> = std::env::vars_os().collect();
            let mut printed = b"what a profile prints first\n".to_vec();
            print_env(&mut printed).unwrap();
            if std::env::vars_os().collect::<Vec<_>>() == before {
                assert_eq!(read_env(&printed), Some(before));
                break;
            }
        }
        let odd = read_env(b"RSEDIT-ENV\0A=1=2\0B=a\nline\0=C:=C:\\\0").unwrap();
        let odd: Vec<_> = odd
            .iter()
            .map(|(name, value)| (name.to_str().unwrap(), value.to_str().unwrap()))
            .collect();
        assert_eq!(odd, [("A", "1=2"), ("B", "a\nline"), ("=C:", "C:\\")]);
        assert_eq!(read_env(b"A=1\0"), None, "nothing without the mark");
    }

    #[cfg(unix)]
    #[test]
    fn executables_finds_a_program_in_a_directory_of_the_path() {
        use std::os::unix::fs::PermissionsExt;
        let sandbox = Sandbox::new("executables");
        let program = sandbox.path("rsedit-tool");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(sandbox.path("notes.txt"), "not a program").unwrap();
        std::fs::create_dir(sandbox.path("directory")).unwrap();
        let path = std::env::join_paths([sandbox.path("missing"), sandbox.0.clone()]).unwrap();
        assert_eq!(local::executables(&path), ["rsedit-tool"]);

        let mut client = Client::start();
        let number = client.request(Op::Executables, |_| {});
        let reply = client.reply(number);
        let mut r = Reader::new(&reply);
        let names: Vec<String> = (0..r.count().unwrap()).map(|_| r.text().unwrap()).collect();
        r.finish().unwrap();
        assert!(
            names.windows(2).all(|two| two[0] < two[1]),
            "sorted, each once"
        );
        assert!(names.iter().any(|name| name == "sh"), "{names:?}");

        let number = client.request(Op::Env, |_| {});
        let reply = client.reply(number);
        let mut r = Reader::new(&reply);
        let variables: Vec<(Vec<u8>, Vec<u8>)> = (0..r.count().unwrap())
            .map(|_| (r.bytes().unwrap().to_vec(), r.bytes().unwrap().to_vec()))
            .collect();
        r.finish().unwrap();
        assert!(
            variables
                .iter()
                .any(|(name, value)| name == b"PATH" && !value.is_empty()),
            "the environment has a PATH"
        );
        client.close().unwrap();
    }

    /// Watches PATH through the agent, with the stamp it has now, looking
    /// every 10 ms; returns the number of the `Watch`.
    fn watch(client: &mut Client, path: &Path) -> u32 {
        let stamp = disk::try_stamp(path).unwrap();
        let number = client.request(Op::Watch, |w| {
            w.path(path).bool(stamp.is_some());
            if let Some(stamp) = stamp {
                w.stamp(stamp.len, stamp.modified);
            }
            w.u32(10);
        });
        assert!(client.reply(number).is_empty());
        number
    }

    #[test]
    fn a_watch_sends_an_event_after_a_write_and_none_without_changes() {
        let sandbox = Sandbox::new("watch");
        let (still, written) = (sandbox.path("still.txt"), sandbox.path("written.txt"));
        std::fs::write(&still, "still").unwrap();
        std::fs::write(&written, "before").unwrap();
        let mut client = Client::start();
        // The file watched first is looked at whenever the other is.
        let still_watch = watch(&mut client, &still);
        let written_watch = watch(&mut client, &written);

        disk::write_atomically(&written, b"after, and longer").unwrap();
        let event = client.frame();
        assert_eq!(
            (event.kind, event.number),
            (Kind::Event, written_watch),
            "only the file written has changed"
        );
        let stamp = disk::try_stamp(&written).unwrap().unwrap();
        let mut r = Reader::new(&event.body);
        assert_eq!(r.u8().unwrap(), 1, "a file is there");
        assert_eq!(r.stamp().unwrap(), (stamp.len, stamp.modified));
        r.finish().unwrap();

        let number = client.request(Op::Unwatch, |w| {
            w.u32(written_watch);
        });
        assert!(client.reply(number).is_empty());
        disk::write_atomically(&written, b"again").unwrap();
        std::fs::remove_file(&still).unwrap();
        let event = client.frame();
        assert_eq!(
            (event.kind, event.number),
            (Kind::Event, still_watch),
            "nothing for the file no longer watched"
        );
        assert_eq!(event.body, [0], "the file is gone");
        client.close().unwrap();
    }
    // ----------------------------------------------------------------
    // The versions kept
    // ----------------------------------------------------------------

    /// Makes, under SANDBOX, `rsedit/agent/VERSION/rsedit-agent` for each
    /// of VERSIONS, the first installed longest ago, a minute apart; returns
    /// the directory of the versions.
    #[cfg(unix)]
    fn installed(sandbox: &Sandbox, versions: &[&str]) -> PathBuf {
        let root = sandbox.path("rsedit/agent");
        let start = std::time::SystemTime::now() - Duration::from_secs(3600);
        for (n, version) in versions.iter().enumerate() {
            let directory = root.join(version);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("rsedit-agent"), b"agent").unwrap();
            std::fs::File::open(&directory)
                .unwrap()
                .set_modified(start + Duration::from_secs(60 * n as u64))
                .unwrap();
        }
        root
    }

    fn versions_in(root: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    #[test]
    fn the_newest_two_versions_and_the_running_one_stay() {
        use crate::agent::versions::{KEPT, tidy};
        let sandbox = Sandbox::new("versions");
        let root = installed(&sandbox, &["0.1.0", "0.2.0", "0.3.0", "0.4.0", "0.5.0"]);
        // A copy cut short, in the oldest, goes with it; the oldest still.
        std::fs::write(root.join("0.1.0/rsedit-agent.4242"), b"ag").unwrap();
        std::fs::File::open(root.join("0.1.0"))
            .unwrap()
            .set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();

        // The running agent is 0.2.0, an older editor's.
        let tidied = tidy(&root.join("0.2.0/rsedit-agent"), KEPT);

        assert!(tidied.failed.is_empty(), "{:?}", tidied.failed);
        assert_eq!(tidied.removed.len(), 2, "{:?}", tidied.removed);
        assert_eq!(versions_in(&root), ["0.2.0", "0.4.0", "0.5.0"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_version_that_holds_more_than_an_agent_stays_and_says_why() {
        use crate::agent::versions::tidy;
        let sandbox = Sandbox::new("versions-other");
        let root = installed(&sandbox, &["0.1.0", "0.2.0", "0.3.0"]);
        std::fs::write(root.join("0.1.0/notes.txt"), b"mine").unwrap();
        // Set again: the file changed the directory's time.
        std::fs::File::open(root.join("0.1.0"))
            .unwrap()
            .set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
        // Not a version's name: never looked into.
        std::fs::create_dir_all(root.join("not a version")).unwrap();

        let tidied = tidy(&root.join("0.3.0/rsedit-agent"), 1);

        assert_eq!(tidied.removed, [root.join("0.2.0")]);
        assert_eq!(tidied.failed.len(), 1, "{:?}", tidied.failed);
        assert!(
            tidied.failed[0].1.contains("notes.txt"),
            "{:?}",
            tidied.failed
        );
        assert_eq!(versions_in(&root), ["0.1.0", "0.3.0", "not a version"]);
        assert!(root.join("0.1.0/rsedit-agent").exists(), "touched nothing");
    }

    #[test]
    fn an_agent_anywhere_else_takes_nothing_away() {
        use crate::agent::versions::tidy;
        let sandbox = Sandbox::new("versions-elsewhere");
        // A build's directory: target/debug/rsedit-agent beside target/release.
        for directory in ["target/debug", "target/release", "target/other"] {
            std::fs::create_dir_all(sandbox.path(directory)).unwrap();
            std::fs::write(sandbox.path(directory).join("rsedit-agent"), b"agent").unwrap();
        }
        let tidied = tidy(&sandbox.path("target/debug/rsedit-agent"), 0);
        assert!(tidied.removed.is_empty() && tidied.failed.is_empty());
        assert!(sandbox.path("target/release/rsedit-agent").exists());
        // Nor does a program that is not the agent, even where agents are.
        std::fs::create_dir_all(sandbox.path("rsedit/agent/0.1.0")).unwrap();
        std::fs::create_dir_all(sandbox.path("rsedit/agent/0.2.0")).unwrap();
        let tidied = tidy(&sandbox.path("rsedit/agent/0.2.0/other"), 0);
        assert!(tidied.removed.is_empty() && tidied.failed.is_empty());
        assert!(sandbox.path("rsedit/agent/0.1.0").exists());
    }
}
