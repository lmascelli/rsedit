//! A connection to an agent served in the test's own process, on pipes: a
//! hundred requests in flight together, a long write and a long read with a
//! `Ping` answered in its middle, a channel left unread that holds its
//! process, a process fed and read past its windows, and the agent's death,
//! which whoever waits hears as `Lost`; and a program that is no agent.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
#[cfg(test)]
mod tests {
    use crate::host::local::{Leads, Spec};
    use crate::host::remote::connection::{Body, Connection, RemoteError, State};
    use crate::serve_agent;
    use crate::wire::{Kind, Op, Reader, Status};
    use crate::work::Stop;
    use std::io::{PipeWriter, Read, Write};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    /// How long the agent may take to answer, at most: the first hello of
    /// the run waits for the hash of this test's executable.
    const DEADLINE: Duration = Duration::from_secs(120);

    /// What a channel of a process starts with: what the agent sends before
    /// the editor grants more.
    const WINDOW: usize = 256 * 1024;

    fn deadline() -> Instant {
        Instant::now() + DEADLINE
    }

    /// A directory of this test's own, removed when it goes.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rsedit-connection-{name}"));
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

    /// Starts BODY as the editor's `spawn_work` would: on a thread of its
    /// own, with a stop no one raises.
    fn spawn(name: &str, body: Body) -> bool {
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || body(&Stop::default()))
            .is_ok()
    }

    /// The agent's output, which the test closes as the agent's death would.
    #[derive(Clone)]
    struct Agent(Arc<Mutex<Option<PipeWriter>>>);

    impl Write for Agent {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            match self.0.lock().unwrap().as_mut() {
                Some(output) => output.write(buf),
                None => Err(std::io::ErrorKind::BrokenPipe.into()),
            }
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Agent {
        /// Closes the agent's output: what the editor sees of a killed agent.
        fn kill(&self) {
            self.0.lock().unwrap().take();
        }
    }

    /// Serves an agent in a thread, on two pipes, and connects to it.
    fn connect() -> (Connection, Agent) {
        let (agent_in, output) = std::io::pipe().expect("a pipe");
        let (input, agent_out) = std::io::pipe().expect("a pipe");
        let agent = Agent(Arc::new(Mutex::new(Some(agent_out))));
        let served = agent.clone();
        std::thread::spawn(move || serve_agent(agent_in, served));
        let connection = Connection::over(
            "agent",
            input,
            output,
            std::io::empty(),
            || {},
            &spawn,
            |_| {},
        )
        .expect("a connection");
        (connection, agent)
    }

    /// Starts PROGRAM with ARGUMENTS through CONNECTION, its errors apart and
    /// in the agent's group; returns its number.
    #[cfg(unix)]
    fn start(connection: &Connection, program: &str, arguments: &[&str]) -> u32 {
        let started = connection.call(
            Op::Spawn,
            |w| {
                w.text(program).count(arguments.len());
                for argument in arguments {
                    w.text(argument);
                }
                w.text(&std::env::temp_dir().to_string_lossy())
                    .count(0)
                    .bool(false)
                    .bool(false);
            },
            DEADLINE,
        );
        Reader::new(&started.expect("started").reply).u32().unwrap()
    }

    /// Returns how the process of EXIT ended: the `u8` and the `i32`.
    #[cfg(unix)]
    fn ended(exit: &mpsc::Receiver<crate::wire::Frame<Kind>>) -> (u8, i32) {
        let exit = exit.recv_timeout(DEADLINE).expect("its exit");
        let mut r = Reader::new(&exit.body);
        (r.u8().unwrap(), r.i32().unwrap())
    }

    #[test]
    fn a_hundred_requests_in_flight_are_each_answered_by_number() {
        let sandbox = Sandbox::new("hundred");
        let paths: Vec<PathBuf> = (0..100)
            .map(|length| {
                let path = sandbox.path(&length.to_string());
                std::fs::write(&path, vec![b'x'; length]).unwrap();
                path
            })
            .collect();
        let (connection, _agent) = connect();
        let hello = connection.ready(DEADLINE).expect("a hello");
        assert_eq!(connection.hello(), Some(hello));

        let pending: Vec<_> = paths
            .iter()
            .map(|path| {
                connection
                    .request(Op::Stat, |w| {
                        w.path(path);
                    })
                    .expect("sent")
            })
            .collect();
        // Waited for from the last: each has its own answer, in any order.
        for (length, pending) in pending.into_iter().enumerate().rev() {
            let answer = pending.wait(deadline()).expect("an answer");
            let found = Status::read_found(&mut Reader::new(&answer.reply)).expect("a status");
            assert_eq!(found.unwrap().unwrap().len, length as u64);
        }
    }

    #[test]
    fn a_long_write_and_a_long_read_come_whole_and_a_ping_is_answered_in_between() {
        let sandbox = Sandbox::new("long-read");
        let path = sandbox.path("long");
        let contents: Vec<u8> = (0..16 * 1024 * 1024u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        let (connection, _agent) = connect();

        let write = connection
            .request(Op::Write, |w| {
                w.path(&path).bool(false).u64(contents.len() as u64);
            })
            .expect("sent");
        connection.part(write.number(), &contents).expect("queued");
        let written = write.wait(deadline()).expect("written");
        assert_eq!(written.reply[0], 0, "written, with its new stamp");

        let mut read = connection
            .request(Op::Read, |w| {
                w.path(&path).u64(u64::MAX);
            })
            .expect("sent");
        assert_eq!(read.next(deadline()).expect("the stamp").kind, Kind::Part);
        let delay = connection
            .ping(DEADLINE)
            .expect("a pong while the read goes on");
        assert_eq!(connection.delay(), Some(delay));
        let answer = read.wait(deadline()).expect("the rest of the file");
        assert!(
            answer.parts.concat() == contents,
            "four times the agent's widest window: the connection answered its pings"
        );
        assert!(answer.reply.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_channel_left_unread_holds_its_process_until_it_is_read() {
        const SIZE: usize = 7 * 64 * 1024;
        let (connection, _agent) = connect();
        let process = start(&connection, "dd", &["if=/dev/zero", "bs=65536", "count=7"]);
        let exit = connection.listen(Kind::Exit, process);
        let mut output = connection.reader(process + 1);

        assert_eq!(output.wait_for(WINDOW, deadline()), WINDOW);
        connection.ping(DEADLINE).expect("a round trip");
        assert_eq!(
            output.wait_for(0, Instant::now()),
            WINDOW,
            "not a byte past the window"
        );
        // What is left is more than a pipe holds: the program waits on it.
        assert!(exit.try_recv().is_err(), "the program has not ended");

        let mut all = Vec::new();
        output.read_to_end(&mut all).expect("read to its end");
        assert_eq!(all.len(), SIZE, "each byte read was granted back");
        assert_eq!(ended(&exit), (0, 0));
    }

    #[cfg(unix)]
    #[test]
    fn a_process_fed_and_read_past_both_windows_gives_back_what_it_was_given() {
        const SIZE: usize = 4 * WINDOW;
        let (connection, _agent) = connect();
        let process = start(&connection, "cat", &[]);
        let exit = connection.listen(Kind::Exit, process);
        let mut input = connection.writer(process);
        let mut output = connection.reader(process + 1);
        let contents: Vec<u8> = (0..SIZE).map(|i| (i % 251) as u8).collect();

        let sent = contents.clone();
        let feeding = std::thread::spawn(move || {
            input.write_all(&sent)?;
            input.close()
        });
        let mut all = Vec::new();
        output.read_to_end(&mut all).expect("its output to its end");
        feeding.join().unwrap().expect("written, then closed");
        assert!(all == contents, "{} bytes back of {SIZE}", all.len());
        assert_eq!(ended(&exit), (0, 0));
    }

    #[test]
    fn whoever_waits_hears_lost_when_the_agent_dies() {
        let sandbox = Sandbox::new("lost");
        let (connection, agent) = connect();
        connection.ready(DEADLINE).expect("a hello");
        // A write whose bytes never come: the agent waits for them, and its
        // answer waits with it. And a channel nothing comes on.
        let write = connection
            .request(Op::Write, |w| {
                w.path(&sandbox.path("never")).bool(false).u64(10);
            })
            .expect("sent");
        let mut output = connection.reader(1);
        let waiting = std::thread::spawn(move || write.wait(deadline()).map(drop));
        let reading = std::thread::spawn(move || {
            let mut buf = [0u8; 8];
            output.read(&mut buf).map_err(|why| why.kind())
        });

        agent.kill();
        assert_eq!(waiting.join().unwrap(), Err(RemoteError::Lost));
        assert_eq!(
            reading.join().unwrap(),
            Err(std::io::ErrorKind::ConnectionAborted)
        );
        assert_eq!(connection.state(), State::Lost);
        let next = connection.call(
            Op::Stat,
            |w| {
                w.path(&sandbox.0);
            },
            DEADLINE,
        );
        assert_eq!(
            next.unwrap_err(),
            RemoteError::Lost,
            "and whoever asks next"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_ends_without_a_hello_is_lost_with_its_errors_in_the_log() {
        let (logged, lines) = mpsc::channel();
        let spec = Spec {
            program: "sh".into(),
            arguments: vec!["-c".into(), "echo no agent here >&2".into()],
            directory: std::env::temp_dir().to_string_lossy().into_owned(),
            variables: Vec::new(),
            input: true,
            merged: false,
            leads: Leads::Session,
        };
        let log = move |line: &str| {
            let _ = logged.send(line.to_string());
        };
        let connection = Connection::start("no-agent", spec, &spawn, log).expect("started");

        assert_eq!(connection.ready(DEADLINE), Err(RemoteError::Lost));
        assert_eq!(lines.recv_timeout(DEADLINE).as_deref(), Ok("no agent here"));
        assert_eq!(connection.errors(), ["no agent here"]);
    }
}
