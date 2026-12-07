//! The command line: which files to open, and the options before them.
//!
//! Design: `doc/architettura-editor.typ, <ciclo-vita>`.
use crate::Options;
use std::ffi::OsString;
use std::path::PathBuf;

#[test]
fn cli_keeps_paths_and_handles_option_terminator() {
    let args = ["--gui", "--font", "mono.ttf", "one.rs", "--", "--two.rs"].map(OsString::from);
    let options = Options::parse(args).unwrap();
    assert!(options.gui);
    assert_eq!(options.font, Some(PathBuf::from("mono.ttf")));
    assert_eq!(
        options.files,
        vec![PathBuf::from("one.rs"), PathBuf::from("--two.rs")]
    );
    assert!(Options::parse([OsString::from("--font")]).is_err());
}

#[test]
fn gui_fallback_fonts_are_kept_in_the_order_they_are_given() {
    let args = [
        "--fallback-font",
        "cjk.ttc",
        "--font",
        "mono.ttf",
        "--fallback-font",
        "sym.ttf",
    ];
    let options = Options::parse(args.map(OsString::from)).unwrap();
    assert_eq!(
        options.fallback_fonts,
        vec![PathBuf::from("cjk.ttc"), PathBuf::from("sym.ttf")]
    );
    assert!(options.files.is_empty());
    assert!(Options::parse([OsString::from("--fallback-font")]).is_err());
}

#[test]
fn restore_data_is_an_option_and_after_the_terminator_a_file() {
    let options = Options::parse([OsString::from("--restore-data")]).unwrap();
    assert!(options.restore_data);
    assert!(options.files.is_empty());
    let options = Options::parse(["--", "--restore-data"].map(OsString::from)).unwrap();
    assert!(!options.restore_data);
    assert_eq!(options.files, vec![PathBuf::from("--restore-data")]);
}

#[test]
fn agents_is_an_option_and_after_the_terminator_a_file() {
    let options = Options::parse([OsString::from("--agents")]).unwrap();
    assert!(options.agents);
    assert!(options.files.is_empty());
    let options = Options::parse(["--", "--agents"].map(OsString::from)).unwrap();
    assert!(!options.agents);
    assert_eq!(options.files, vec![PathBuf::from("--agents")]);
}

#[test]
fn server_takes_a_session_name_and_sessions_is_a_flag() {
    let options = Options::parse(["--server", "work-1_a.b", "notes.txt"].map(OsString::from))
        .unwrap();
    assert_eq!(options.server.as_deref(), Some("work-1_a.b"));
    assert_eq!(options.files, vec![PathBuf::from("notes.txt")]);
    assert!(!options.sessions);
    assert!(Options::parse([OsString::from("--sessions")]).unwrap().sessions);
    assert!(Options::parse([OsString::from("--server")]).is_err());
    let options = Options::parse(["--", "--server", "--sessions"].map(OsString::from)).unwrap();
    assert_eq!(options.server, None);
    assert!(!options.sessions);
    assert_eq!(options.files.len(), 2);
}

#[test]
fn attach_takes_a_session_name_and_goes_with_gui() {
    let options = Options::parse(["--attach", "work", "--gui"].map(OsString::from)).unwrap();
    assert_eq!(options.attach.as_deref(), Some("work"));
    assert!(options.gui);
    assert!(Options::parse([OsString::from("--attach")]).is_err());
    assert!(Options::parse(["--attach", "host/work"].map(OsString::from)).is_err());
}

#[test]
fn a_session_name_is_letters_digits_and_three_signs_at_most_32() {
    let parse = |name: &str| Options::parse([OsString::from("--server"), OsString::from(name)]);
    assert!(parse(&"a".repeat(32)).is_ok());
    for refused in ["", ".", "..", "a/b", "../up", "with space", "è", &"a".repeat(33)] {
        assert!(parse(refused).is_err(), "{refused:?} names no session");
    }
}

#[test]
fn attach_takes_a_host_before_the_last_colon_and_attach_stdio_a_name() {
    let options = Options::parse(["--attach", "leo@[::1]#2222:work"].map(OsString::from)).unwrap();
    assert_eq!(options.attach.as_deref(), Some("work"));
    let host = options.host.map(|host| host.to_string());
    assert_eq!(host.as_deref(), Some("leo@[::1]#2222"));
    let options = Options::parse(["--attach", "work"].map(OsString::from)).unwrap();
    assert_eq!(options.host, None);
    assert!(Options::parse(["--attach", "-oProxyCommand=x:work"].map(OsString::from)).is_err());
    assert!(Options::parse(["--attach", "dev:"].map(OsString::from)).is_err());
    let options = Options::parse(["--attach-stdio", "work"].map(OsString::from)).unwrap();
    assert_eq!(options.attach_stdio.as_deref(), Some("work"));
    assert!(Options::parse([OsString::from("--attach-stdio")]).is_err());
}
