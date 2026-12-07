//! Which machine a name is on: `EditorState::host_of`, this one with the name
//! whole when its prefix names no machine, and the machine of the prefix's
//! connection with the path there. And that `Host::Remote`, on a connection to an agent
//! served in the test's own process, answers each operation on a directory
//! as `Host::Local` does on the same one.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::create_global_env;
    use crate::host::remote::connection::{Body, Connection};
    use crate::host::{Host, Refusal, Rules, Walked, WriteFailure};
    use crate::serve_agent;
    use crate::work::Stop;
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    /// How long the agent may take to say hello, at most: the first of the
    /// run waits for the hash of this test's executable.
    const DEADLINE: Duration = Duration::from_secs(120);

    /// Starts BODY as the editor's `spawn_work` would: on a thread of its
    /// own, with a stop no one raises.
    fn spawn(name: &str, body: Body) -> bool {
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || body(&Stop::default()))
            .is_ok()
    }

    /// Serves an agent in a thread, on two pipes, and connects to it, once it
    /// has said hello.
    fn connect() -> Arc<Connection> {
        let (agent_in, output) = std::io::pipe().expect("a pipe");
        let (input, agent_out) = std::io::pipe().expect("a pipe");
        std::thread::spawn(move || serve_agent(agent_in, agent_out));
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
        connection.ready(DEADLINE).expect("a hello");
        Arc::new(connection)
    }

    /// A directory of this test's own, removed when it goes.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rsedit-host-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creating the sandbox");
            Sandbox(dir)
        }

        fn root(&self) -> String {
            self.0.to_string_lossy().into_owned()
        }

        fn path(&self, name: &str) -> String {
            self.0.join(name).to_string_lossy().into_owned()
        }

        fn write(&self, name: &str, contents: &[u8]) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A tree with a little of everything: text, a file that looks binary,
    /// a hidden one, an ignore file, directories two deep, and links, one
    /// that points nowhere.
    fn tree(name: &str) -> Sandbox {
        let sandbox = Sandbox::new(name);
        sandbox.write("a.txt", b"alpha\n");
        sandbox.write("b.rs", b"fn main() {}\n");
        sandbox.write("binary", b"\x00\x01\x02\x00");
        sandbox.write(".hidden", b"secret\n");
        sandbox.write(".gitignore", b"*.log\n");
        sandbox.write("noise.log", b"noise\n");
        sandbox.write("sub/c.txt", b"gamma\n");
        sandbox.write("sub/deep/d.txt", b"delta\n");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(sandbox.path("a.txt"), sandbox.path("link")).unwrap();
            std::os::unix::fs::symlink(sandbox.path("nowhere"), sandbox.path("broken")).unwrap();
        }
        sandbox
    }

    fn kind<T>(result: std::io::Result<T>) -> Result<T, std::io::ErrorKind> {
        result.map_err(|why| why.kind())
    }

    #[test]
    fn a_local_name_is_on_this_machine_whole() {
        let (ctx, _env) = create_global_env::<GapBuffer>().expect("global env");
        assert_eq!(
            ctx.host_of("/etc/hosts"),
            (Host::Local, "/etc/hosts".to_string())
        );
    }

    #[test]
    fn a_remote_name_whose_prefix_names_no_machine_is_on_this_machine_whole() {
        let (ctx, _env) = create_global_env::<GapBuffer>().expect("global env");
        assert_eq!(
            ctx.host_of("/ssh:-oProxyCommand=x:/etc/hosts"),
            (Host::Local, "/ssh:-oProxyCommand=x:/etc/hosts".to_string())
        );
    }

    #[test]
    fn a_connection_ready_and_then_closed_runs_remote_connection_functions() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let run = |src: &str| {
            let ast = risp::Parser::new(&format!("(progn {src})"))
                .next()
                .expect("the test must parse");
            risp::eval(&ast, env.clone(), &ctx).expect("evaluating")
        };
        run(r#"(setq told nil)
               (defun probe-state (prefix state) (setq told (append told (list (list prefix state)))))
               (add-hook nil "remote-connection-functions" 'probe-state)"#);
        let connection = connect();
        ctx.connected("/ssh:dev:", connection.clone());
        ctx.tick(&env);
        connection.close();
        ctx.tick(&env);
        ctx.tick(&env);
        assert_eq!(
            run("told"),
            run(r#"'(("/ssh:dev:" ready) ("/ssh:dev:" closed))"#)
        );
    }

    #[test]
    fn a_remote_name_whose_prefix_has_a_connection_is_on_its_machine() {
        let (ctx, _env) = create_global_env::<GapBuffer>().expect("global env");
        let connection = connect();
        ctx.connected("/ssh:dev:", connection.clone());
        assert_eq!(
            ctx.host_of("/ssh:dev:/etc/hosts"),
            (Host::Remote(connection), "/etc/hosts".to_string())
        );
        assert_eq!(
            ctx.host_of("/ssh:-other:/etc/hosts"),
            (Host::Local, "/ssh:-other:/etc/hosts".to_string())
        );
        assert_eq!(
            ctx.host_of("/etc/hosts"),
            (Host::Local, "/etc/hosts".to_string())
        );
    }

    #[test]
    fn the_questions_on_a_connection_are_answered_as_on_this_machine() {
        let sandbox = tree("questions");
        let (local, remote) = (Host::Local, Host::Remote(connect()));
        let paths = [
            "", "a.txt", "binary", "sub", "sub/deep", "missing", "link", "broken",
        ]
        .map(|name| sandbox.path(name));
        for path in paths.iter().chain([&sandbox.root()]) {
            assert_eq!(remote.exists(path), local.exists(path), "exists {path}");
            assert_eq!(
                remote.resolves(path),
                local.resolves(path),
                "resolves {path}"
            );
            assert_eq!(remote.is_dir(path), local.is_dir(path), "is_dir {path}");
            let at = Path::new(path);
            assert_eq!(remote.holds(at), local.holds(at), "holds {path}");
            assert_eq!(
                kind(remote.stat(path)),
                kind(local.stat(path)),
                "stat {path}"
            );
            assert_eq!(
                kind(remote.try_stamp(path)),
                kind(local.try_stamp(path)),
                "try_stamp {path}"
            );
            assert_eq!(
                kind(remote.entry_count(path)),
                kind(local.entry_count(path)),
                "entry_count {path}"
            );
            assert_eq!(
                kind(remote.read_to_string(path)),
                kind(local.read_to_string(path)),
                "read_to_string {path}"
            );
            assert_eq!(
                remote.file_text(path),
                local.file_text(path),
                "file_text {path}"
            );
            assert_eq!(
                kind(remote.read_stable_bytes(path)),
                kind(local.read_stable_bytes(path)),
                "read_stable_bytes {path}"
            );
            for dirs_first in [false, true] {
                assert_eq!(
                    kind(remote.list_dir(path, dirs_first)),
                    kind(local.list_dir(path, dirs_first)),
                    "list_dir {path} {dirs_first}"
                );
            }
        }
        assert!(remote.exists(&sandbox.path("a.txt")) && !remote.exists(&sandbox.path("missing")));

        let root = sandbox.root();
        for typed in [
            format!("{root}/"),
            format!("{root}/s"),
            format!("{root}/.h"),
        ] {
            let here = local.file_completions(&typed, "/", Vec::new);
            assert!(!here.is_empty(), "completions of {typed}");
            assert_eq!(remote.file_completions(&typed, "/", Vec::new), here, "{typed}");
            let prefixed: Vec<String> =
                here.iter().map(|name| format!("/ssh:dev:{name}")).collect();
            assert_eq!(
                remote.file_completions(&format!("/ssh:dev:{typed}"), "/", Vec::new),
                prefixed,
                "/ssh:dev:{typed}"
            );
        }
        assert_eq!(
            remote.file_completions("s", &root, Vec::new),
            local.file_completions("s", &root, Vec::new)
        );
    }

    #[test]
    fn the_walks_on_a_connection_find_what_they_find_on_this_machine() {
        let sandbox = tree("walks");
        let (local, remote) = (Host::Local, Host::Remote(connect()));
        let root = sandbox.root();
        let prune: HashSet<String> = ["deep".to_string()].into();
        let suffixes = [".rs".to_string()];
        for limit in [100, 2] {
            let walked = remote.walk_files(&root, &prune, &suffixes, limit, &|| true);
            assert!(!walked.0.is_empty());
            assert_eq!(
                walked,
                local.walk_files(&root, &prune, &suffixes, limit, &|| true),
                "walk_files at most {limit}"
            );
        }
        assert_eq!(
            remote.walk_files(&root, &prune, &suffixes, 100, &|| false),
            local.walk_files(&root, &prune, &suffixes, 100, &|| false),
        );

        let rules = Rules {
            exclude: vec!["*.rs".to_string()],
            ignore_files: vec![".gitignore".to_string()],
            limit: 100,
        };
        for (root, keep_going) in [
            (root.clone(), true),
            (root.clone(), false),
            (sandbox.path("missing"), true),
        ] {
            let mut shown = Vec::new();
            let there = remote.index(&root, &rules, &|| keep_going, &mut |names| {
                shown.extend_from_slice(names)
            });
            shown.sort();
            assert_eq!(shown, there.0, "what the remote walk showed of {root}");
            let here = local.index(&root, &rules, &|| keep_going, &mut |_| {});
            assert_eq!(there, here, "index of {root}, going on: {keep_going}");
        }
        let (found, walked) = remote.index(&root, &rules, &|| true, &mut |_| {});
        assert_eq!(walked, Walked::Complete);
        assert!(found.iter().any(|name| &**name == "sub/deep/d.txt"));
        assert!(
            !found
                .iter()
                .any(|name| name.ends_with(".rs") || name.ends_with(".log"))
        );
    }

    #[test]
    fn the_changes_on_a_connection_are_made_and_refused_as_on_this_machine() {
        let sandbox = tree("changes");
        let (local, remote) = (Host::Local, Host::Remote(connect()));
        let (a, b, sub) = (
            sandbox.path("a.txt"),
            sandbox.path("b.rs"),
            sandbox.path("sub"),
        );

        let refused = |host: &Host| {
            [
                host.rename(&a, &b),
                host.copy(&a, &b, false),
                host.copy(&sub, &sandbox.path("elsewhere"), false),
                host.copy(&sub, &sandbox.path("sub/deep/again"), true),
            ]
            .map(|done| match done {
                Err(Refusal::Exists) => "exists",
                Err(Refusal::Directory) => "directory",
                Err(Refusal::IntoItself) => "into itself",
                Err(Refusal::Failed(_)) => "failed",
                Ok(()) => "done",
            })
        };
        assert_eq!(refused(&remote), refused(&local));
        assert_eq!(
            refused(&local),
            ["exists", "exists", "directory", "into itself"]
        );
        assert_eq!(
            kind(remote.delete(&sub, false)),
            kind(local.delete(&sub, false))
        );

        let (copy, moved) = (sandbox.path("copy"), sandbox.path("moved"));
        remote.copy(&sub, &copy, true).expect("copied");
        assert_eq!(
            local.read_to_string(&format!("{copy}/deep/d.txt")).unwrap(),
            "delta\n"
        );
        remote.rename(&copy, &moved).expect("renamed");
        assert!(!local.exists(&copy) && local.is_dir(&moved));
        remote.delete(&moved, true).expect("deleted");
        assert!(!local.exists(&moved));

        let before = local.try_stamp(&a).unwrap();
        let written = remote
            .write_checked(&a, b"written\n", before)
            .expect("written");
        assert_eq!(local.try_stamp(&a).unwrap(), Some(written));
        assert_eq!(local.read_to_string(&a).unwrap(), "written\n");
        let conflict = |host: &Host| match host.write_checked(&a, b"lost\n", before) {
            Err(WriteFailure::Conflict(found)) => found,
            other => panic!("not a conflict: {other:?}"),
        };
        assert_eq!(conflict(&remote), Some(written));
        assert_eq!(conflict(&local), Some(written));

        let new = sandbox.path("new.txt");
        let made = remote.write_checked(&new, b"", None).expect("made");
        assert_eq!(
            local.stat(&new).unwrap().map(|found| found.stamp),
            Some(made)
        );
        assert_eq!(
            remote.read_stable(&new).unwrap(),
            local.read_stable(&new).unwrap()
        );
    }
}
