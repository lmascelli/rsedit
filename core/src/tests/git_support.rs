//! What the tests of the git modules share: a repository of one test's own,
//! and an editor whose keys are followed until git has answered. Git itself
//! runs: what a module makes of a repository is asked of git, not of the
//! module.
//!
//! Design: `doc/architettura-editor.typ, <mod-git>`.
use crate::buffer::gap_buffer::GapBuffer;
use crate::editor::{EditorState, create_global_env};
#[cfg(unix)]
use crate::host::remote::connection::{Body, Connection};
use crate::input::parse_key_sequence;
#[cfg(unix)]
use crate::serve_agent;
use crate::tests::shipped::module_source;
#[cfg(unix)]
use crate::work::Stop;
use risp::{Env, LispExp, Parser, eval};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) type Ctx = EditorState<GapBuffer>;

/// How long a test waits before it says that git did not answer. Only one
/// that fails waits so long: on a busy machine the slowest take many times
/// what they take alone.
pub(crate) const PATIENCE: Duration = Duration::from_secs(60);

/// A repository in a directory of one test's own, removed when it ends.
pub(crate) struct Repository(PathBuf);

impl Repository {
    /// A repository whose first commit, "First", has FILES.
    pub(crate) fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("rsedit-git-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the directory");
        // The names the system gives it, so that they are those git finds.
        let repository = Self(dir.canonicalize().expect("the directory's own name"));
        repository.git(&["init", "-q", "-b", "main", "."]);
        // Nothing of the settings of who runs the tests, in the editor either.
        repository.append(
            ".git/config",
            "[user]\n\tname = Ada\n\temail = ada@example.com\n\
             [core]\n\tautocrlf = false\n\thooksPath = /dev/null\n\texcludesFile = /dev/null\n\
             [commit]\n\tgpgSign = false\n[tag]\n\tgpgSign = false\n\
             [status]\n\tshowUntrackedFiles = normal\n\trenames = true\n\
             [merge]\n\tconflictStyle = merge\n\
             [protocol \"file\"]\n\tallow = always\n",
        );
        repository.commit("First", files);
        repository
    }

    /// Writes FILES and commits everything, with the message MESSAGE.
    pub(crate) fn commit(&self, message: &str, files: &[(&str, &str)]) {
        for (name, text) in files {
            self.write(name, text);
        }
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
    }

    /// Returns what git, run with ARGS, prints; it must do it.
    pub(crate) fn git(&self, args: &[&str]) -> String {
        let (done, said) = self.try_git(args);
        assert!(done, "git {args:?}: {said}");
        said
    }

    /// Runs git with ARGS, and returns whether it did it and what it said.
    pub(crate) fn try_git(&self, args: &[&str]) -> (bool, String) {
        let answer = Command::new("git")
            .args(args)
            .current_dir(&self.0)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_EDITOR", ":")
            .env("LC_ALL", "C")
            .env("GIT_AUTHOR_DATE", "2026-01-02T03:04:05Z")
            .env("GIT_COMMITTER_DATE", "2026-01-02T03:04:05Z")
            .output()
            .expect("git runs");
        let said = if answer.status.success() {
            answer.stdout
        } else {
            answer.stderr
        };
        (
            answer.status.success(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// NAME under the top directory, as Lisp writes a path.
    pub(crate) fn lisp(&self, name: &str) -> String {
        format!("{}/{name}", self.0.display())
    }

    /// The name of the buffer that shows WHAT of it.
    pub(crate) fn buffer(&self, what: &str) -> String {
        let name = self.0.file_name().expect("a name").to_string_lossy();
        format!("*{name}-{what}*")
    }

    pub(crate) fn write(&self, name: &str, text: &str) {
        self.write_bytes(name, text.as_bytes());
    }

    pub(crate) fn write_bytes(&self, name: &str, bytes: &[u8]) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("the parent");
        std::fs::write(&path, bytes).expect("the file written");
    }

    fn append(&self, name: &str, text: &str) {
        let mut whole = self.read(name);
        whole.push_str(text);
        self.write(name, &whole);
    }

    pub(crate) fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).expect("the file read")
    }

    pub(crate) fn remove(&self, name: &str) {
        std::fs::remove_file(self.path(name)).expect("the file removed");
    }

    /// The text NAME has in the index.
    pub(crate) fn staged(&self, name: &str) -> String {
        self.git(&["cat-file", "blob", &format!(":{name}")])
    }

    /// What git status says, a line for each file.
    pub(crate) fn status(&self) -> Vec<String> {
        self.git(&["status", "--short"])
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// The short hash of REVISION.
    pub(crate) fn hash(&self, revision: &str) -> String {
        self.git(&["rev-parse", "--short", revision])
            .trim()
            .to_string()
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A connection to another machine, closed when it goes.
#[cfg(unix)]
pub(crate) struct Far(Arc<Connection>);

#[cfg(unix)]
impl Drop for Far {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// An editor of 80 columns and 40 rows with the git modules, set up as the
/// shipped configuration does.
pub(crate) struct Editor {
    pub(crate) ctx: Ctx,
    pub(crate) env: Arc<Env<Ctx>>,
}

impl Editor {
    pub(crate) fn new() -> Self {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let editor = Self { ctx, env };
        for (name, value) in [("frame-width", 80.0), ("frame-height", 40.0)] {
            editor.env.set_variable(name.into(), LispExp::number(value));
        }
        editor.load(&[
            "commands",
            "debug",
            "common-keymaps",
            "minibuffer",
            "diff",
            "git",
        ]);
        editor.run(r#"(define-key nil "C-x g" 'git-status)"#);
        editor
    }

    /// Loads MODULES, those shipped of these names, in order.
    pub(crate) fn load(&self, modules: &[&str]) {
        for module in modules {
            self.run(&module_source(module));
        }
    }

    /// An editor that shows the status of REPOSITORY.
    pub(crate) fn on(repository: &Repository) -> Self {
        let editor = Self::new();
        editor.run(&format!(
            r#"(with-directory "{}" 'git-status)"#,
            repository.lisp("")
        ));
        editor
    }

    /// Has `/ssh:dev:` be this machine, through an agent served in a thread of
    /// the test.
    #[cfg(unix)]
    pub(crate) fn connect(&self) -> Far {
        fn spawn(name: &str, body: Body) -> bool {
            std::thread::Builder::new()
                .name(name.to_string())
                .spawn(move || body(&Stop::default()))
                .is_ok()
        }
        let (agent_in, output) = std::io::pipe().expect("a pipe");
        let (input, agent_out) = std::io::pipe().expect("a pipe");
        std::thread::spawn(move || serve_agent(agent_in, agent_out));
        let connection = Connection::over(
            "ssh dev",
            input,
            output,
            std::io::empty(),
            || {},
            &spawn,
            |_| {},
        )
        .expect("a connection");
        connection.ready(PATIENCE).expect("a hello from the agent");
        let connection = Arc::new(connection);
        self.ctx.connected("/ssh:dev:", connection.clone());
        Far(connection)
    }

    /// Evaluates SRC and waits for what it started.
    pub(crate) fn run(&self, src: &str) -> LispExp<Ctx> {
        let value = self.start(src);
        self.settle();
        value
    }

    /// Evaluates SRC, and does not wait.
    pub(crate) fn start(&self, src: &str) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, self.env.clone(), &self.ctx)
            .unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// Returns what SRC answers, as Lisp prints it.
    pub(crate) fn printed(&self, src: &str) -> String {
        match self.run(&format!("(prin1-to-string {src})")) {
            LispExp::String(text) => text.to_string(),
            other => panic!("{src} answered {other:?}, not a string"),
        }
    }

    /// Types KEYS, each once what the one before asked for is done.
    pub(crate) fn press(&self, keys: &str) {
        for key in parse_key_sequence(keys).unwrap_or_else(|| panic!("{keys} does not parse")) {
            self.ctx.handle_key_event(key, &self.env);
            self.settle();
        }
    }

    /// Types KEYS one after the other without waiting, and then waits.
    pub(crate) fn press_quickly(&self, keys: &str) {
        for key in parse_key_sequence(keys).unwrap_or_else(|| panic!("{keys} does not parse")) {
            self.ctx.handle_key_event(key, &self.env);
        }
        self.settle();
    }

    /// Types TEXT at a prompt, and Return.
    pub(crate) fn answer(&self, text: &str) {
        let keys: Vec<String> = text
            .chars()
            .map(|c| match c {
                ' ' => "<space>".to_string(),
                c => c.to_string(),
            })
            .collect();
        self.press(&format!("{} <ret>", keys.join(" ")));
    }

    /// Waits until git has answered, and what it said is shown.
    pub(crate) fn settle(&self) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let busy = self.ctx.tick(&self.env);
            if !busy && self.ctx.file_io_idle() && self.idle() {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "git did not answer: {:?}",
                self.ctx.get_logs()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Lets a second go by with nothing typed.
    pub(crate) fn pause(&self) {
        // The wait begins as the frame is drawn.
        let frame = self.ctx.snapshot(&self.env, 80, 40);
        self.ctx.next_redraw_in(&self.env, &frame);
        self.ctx.work().advance(Duration::from_secs(1));
        self.settle();
    }

    /// One turn of the editor's loop, whatever git still has to answer.
    pub(crate) fn step(&self) {
        self.ctx.tick(&self.env);
        std::thread::sleep(Duration::from_millis(1));
    }

    fn idle(&self) -> bool {
        if self.env.get_variable("git--running").is_none() {
            return true;
        }
        self.start(
            "(and (= git--running 0)
                  (not (seq-find (lambda (buffer)
                                   (or (buffer-get 'git-reading buffer)
                                       (buffer-get 'git-taking buffer)
                                       (buffer-get 'git-waiting buffer)))
                                 (all-buffer-names))))",
        )
        .is_truthy()
    }

    pub(crate) fn text(&self, buffer: &str) -> String {
        self.ctx
            .with_buffer(buffer, |b| b.text.to_string())
            .unwrap_or_else(|| panic!("no buffer {buffer}"))
    }

    /// The lines of the current buffer.
    pub(crate) fn lines(&self) -> Vec<String> {
        self.text(&self.ctx.get_current_buffer_name())
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// The line point is on.
    pub(crate) fn line(&self) -> String {
        match self.start("(current-line)") {
            LispExp::String(text) => text.to_string(),
            other => panic!("point's line is {other:?}"),
        }
    }

    /// Goes to the first line that begins with START.
    pub(crate) fn go(&self, start: &str) {
        let line = self
            .lines()
            .iter()
            .position(|line| line.starts_with(start))
            .unwrap_or_else(|| panic!("no line begins with {start}: {:#?}", self.lines()));
        self.start(&format!("(goto-line {})", line + 1));
    }

    pub(crate) fn echo(&self) -> String {
        self.ctx.get_echo_message()
    }

    /// What is said beside the keys offered for what may come next.
    pub(crate) fn offer(&self) -> String {
        self.ctx.transient_message()
    }

    /// The rows of the selected window, each with what the margin has beside
    /// it, up to the last that has something.
    pub(crate) fn shown(&self) -> Vec<String> {
        let frame = self.ctx.snapshot(&self.env, 80, 40);
        let view = frame
            .views
            .iter()
            .find(|view| view.is_focused)
            .expect("a selected window");
        let mut rows: Vec<String> = view
            .lines
            .iter()
            .enumerate()
            .map(|(row, line)| {
                let margin = view.gutter.get(row).map_or("", |cell| &cell.text);
                format!("{margin}{line}").trim_end().to_string()
            })
            .collect();
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows
    }

    /// The question that waits for an answer: a key, or a word at a prompt.
    pub(crate) fn question(&self) -> String {
        let prompt = self.ctx.windows(|windows| {
            let root = windows.root();
            root.window_ids()
                .into_iter()
                .filter_map(|id| root.window(id))
                .find_map(|window| window.prompt.as_ref().map(|prompt| prompt.text.clone()))
        });
        prompt.unwrap_or_else(|| self.ctx.snapshot(&self.env, 80, 40).echo_area.concat())
    }
}
