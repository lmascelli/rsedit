//! The pty of this machine, with real programs on it. On Unix: the program
//! sees a terminal of the size opened, a resize reaches it as `SIGWINCH`,
//! `^C` written stops it, and its end gives its status. On Windows, through
//! ConPTY: `cmd` echoes, a resize reaches it, and stopping the program ends
//! what it started, by its Job Object.
//!
//! Design: `doc/architettura-editor.typ, <term-pty>`.
#[cfg(test)]
mod tests {
    use crate::host::local::{Leads, Spec};
    use crate::host::process::{Ended, Process, reap};
    use crate::host::pty::{Output, Pty};
    use std::io::Read;
    #[cfg(unix)]
    use std::io::Write;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
    use std::time::{Duration, Instant};

    /// How long a program may take to say what it is waited for: a shell
    /// starting on a busy machine, `powershell` on Windows.
    const DEADLINE: Duration = Duration::from_secs(60);

    fn spec(program: &str, arguments: &[&str]) -> Spec {
        Spec {
            program: program.into(),
            arguments: arguments.iter().map(|&argument| argument.into()).collect(),
            directory: std::env::temp_dir().to_string_lossy().into_owned(),
            variables: Vec::new(),
            input: true,
            merged: true,
            leads: Leads::Session,
        }
    }

    /// Opens a pty of COLUMNS by ROWS, starts SPEC on it, and returns the
    /// pty, the program and its output, read on a thread of its own.
    fn start(columns: u16, rows: u16, spec: &Spec) -> (Pty, Process, Reading) {
        let mut pty = Pty::open(columns, rows).expect("opening a pty");
        let process = pty.spawn(spec).expect("starting the program");
        let output = pty.output().expect("the output");
        (pty, process, Reading::new(output))
    }

    /// The output of a program, as it comes, and what has come of it.
    struct Reading {
        pieces: Receiver<Vec<u8>>,
        text: String,
        ended: bool,
    }

    impl Reading {
        fn new(mut output: Output) -> Reading {
            let (send, pieces) = channel();
            std::thread::spawn(move || {
                let mut buffer = [0; 4096];
                while let Ok(read @ 1..) = output.read(&mut buffer) {
                    if send.send(buffer[..read].to_vec()).is_err() {
                        break;
                    }
                }
            });
            Reading {
                pieces,
                text: String::new(),
                ended: false,
            }
        }

        /// Takes the next piece, until DEADLINE: false at the end.
        fn take(&mut self, deadline: Instant) -> bool {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.pieces.recv_timeout(left) {
                Ok(piece) => {
                    self.text.push_str(&String::from_utf8_lossy(&piece));
                    true
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.ended = true;
                    false
                }
                Err(RecvTimeoutError::Timeout) => {
                    panic!("nothing came in time; so far: {:?}", self.text)
                }
            }
        }

        /// Reads until what has come makes FOUND true.
        fn until(&mut self, found: impl Fn(&str) -> bool) {
            let deadline = Instant::now() + DEADLINE;
            while !found(&self.text) {
                assert!(self.take(deadline), "it ended first: {:?}", self.text);
            }
        }

        /// Reads until the output ends, and returns all of it.
        fn to_end(&mut self) -> &str {
            let deadline = Instant::now() + DEADLINE;
            while !self.ended && self.take(deadline) {}
            &self.text
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_program_sees_a_terminal_of_the_size_opened() {
        let (_pty, process, mut reading) = start(80, 24, &spec("sh", &["-c", "stty size; tty"]));
        let text = reading.to_end().to_string();
        assert!(text.contains("24 80"), "the size: {text:?}");
        assert!(text.contains("/dev/"), "the terminal: {text:?}");
        assert_eq!(reap(&process).expect("the end"), Ended::Exited(0), "{text:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_resize_reaches_the_program() {
        let script = "trap 'stty size; exit 0' WINCH; echo ready; while :; do sleep 0.1; done";
        let (pty, process, mut reading) = start(80, 24, &spec("sh", &["-c", script]));
        reading.until(|text| text.contains("ready"));
        pty.resize(100, 40).expect("resizing");
        reading.until(|text| text.contains("40 100"));
        reading.to_end();
        assert_eq!(reap(&process).expect("the end"), Ended::Exited(0));
    }

    #[cfg(unix)]
    #[test]
    fn control_c_written_stops_the_program() {
        let (pty, process, mut reading) =
            start(80, 24, &spec("sh", &["-c", "echo ready; exec sleep 30"]));
        reading.until(|text| text.contains("ready"));
        let mut input = pty.input().expect("the input");
        input.write_all(&[0x03]).expect("writing ^C");
        reading.to_end();
        assert_eq!(
            reap(&process).expect("the end"),
            Ended::Killed(libc::SIGINT)
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_end_of_the_output_gives_the_status() {
        let (_pty, process, mut reading) = start(80, 24, &spec("sh", &["-c", "exit 7"]));
        reading.to_end();
        assert_eq!(reap(&process).expect("the end"), Ended::Exited(7));
    }

    /// Returns TEXT without the control sequences ConPTY draws with, and
    /// without its spaces, which ConPTY may draw as moves of the cursor.
    #[cfg(windows)]
    fn plain(text: &str) -> String {
        let sequences = regex::Regex::new(r"\x1b(\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(\x07|\x1b\\)|.)")
            .expect("the pattern");
        sequences
            .replace_all(text, "")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    }

    #[cfg(windows)]
    #[test]
    fn cmd_echoes_through_conpty() {
        let (_pty, process, mut reading) = start(80, 24, &spec("cmd", &["/c", "echo", "hello"]));
        let text = plain(reading.to_end());
        assert!(text.contains("hello"), "{text:?}");
        assert_eq!(reap(&process).expect("the end"), Ended::Exited(0));
    }

    /// Resized only once the program has said it is there: the ConPTY of
    /// Windows 10 and Server 2022 forgets a resize that comes while the
    /// program is still connecting to it. The size is asked of the console,
    /// not read from `mode con`, which says it in the language of Windows.
    #[cfg(windows)]
    #[test]
    fn a_resize_reaches_the_program() {
        let script = "$w = [Console]::WindowWidth; Write-Output 'ready'; \
                      while ([Console]::WindowWidth -eq $w) { Start-Sleep -Milliseconds 50 }; \
                      Write-Output ('size=' + [Console]::WindowWidth + 'x' + [Console]::WindowHeight)";
        let (pty, process, mut reading) = start(
            80,
            24,
            &spec("powershell", &["-NoProfile", "-Command", script]),
        );
        reading.until(|text| plain(text).contains("ready"));
        pty.resize(100, 30).expect("resizing");
        let text = plain(reading.to_end());
        assert!(text.contains("size=100x30"), "{text:?}");
        assert_eq!(
            reap(&process).expect("the end"),
            Ended::Exited(0),
            "{text:?}"
        );
    }

    /// A resize as the editor's first frame makes one, right after the
    /// program is started: told again once it has connected, it reaches it
    /// all the same. The program waits for it ten seconds at most.
    #[cfg(windows)]
    #[test]
    fn a_resize_at_once_reaches_the_program() {
        let script = "$end = (Get-Date).AddSeconds(10); \
                      while ([Console]::WindowWidth -ne 100 -and (Get-Date) -lt $end) \
                      { Start-Sleep -Milliseconds 50 }; \
                      Write-Output ('size=' + [Console]::WindowWidth + 'x' + [Console]::WindowHeight)";
        let (pty, process, mut reading) = start(
            80,
            24,
            &spec("powershell", &["-NoProfile", "-Command", script]),
        );
        pty.resize(100, 30).expect("resizing");
        let text = plain(reading.to_end());
        assert!(text.contains("size=100x30"), "{text:?}");
        assert_eq!(
            reap(&process).expect("the end"),
            Ended::Exited(0),
            "{text:?}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn stopping_the_program_ends_what_it_started() {
        use crate::host::process::stop_process;
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        // A grandchild in a console of its own: only the job reaches it.
        let script = "$p = Start-Process ping -ArgumentList '-n','120','127.0.0.1' \
                      -WindowStyle Hidden -PassThru; Write-Output ('pid=' + $p.Id); \
                      Start-Sleep 120";
        let (_pty, process, mut reading) = start(
            80,
            24,
            &spec("powershell", &["-NoProfile", "-Command", script]),
        );
        let number = regex::Regex::new(r"pid=(\d+)").expect("the pattern");
        reading.until(|text| number.is_match(&plain(text)));
        let plain = plain(&reading.text);
        let id: u32 = number.captures(&plain).expect("the number")[1]
            .parse()
            .expect("a number");
        // SAFETY: the handle is new, and the only owner of itself.
        let grandchild = unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
            assert!(!handle.is_null(), "the grandchild {id} is there");
            OwnedHandle::from_raw_handle(handle)
        };
        let waited = |milliseconds| unsafe {
            WaitForSingleObject(grandchild.as_raw_handle(), milliseconds)
        };
        assert_eq!(waited(0), WAIT_TIMEOUT, "the grandchild runs");
        stop_process(&process);
        reap(&process).expect("the end");
        assert_eq!(
            waited(DEADLINE.as_millis() as u32),
            WAIT_OBJECT_0,
            "the grandchild has ended"
        );
        reading.to_end();
    }
}
