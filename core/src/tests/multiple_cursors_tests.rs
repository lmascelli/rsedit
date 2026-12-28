use crate::buffer::gap_buffer::GapBuffer;
use crate::editor::{EditorState, create_global_env};
use crate::input::parse_key_sequence;
use crate::tests::shipped::load_default_modules;
use risp::{Env, LispExp, Parser, eval};
use std::sync::Arc;

type Ctx = EditorState<GapBuffer>;

fn run(source: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) -> LispExp<Ctx> {
    let ast = Parser::new(source).next().expect("Lisp form");
    eval(&ast, env.clone(), ctx).unwrap_or_else(|error| panic!("{source}: {error:?}"))
}

fn editor(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
    let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
    load_default_modules(&env, &ctx);
    ctx.with_current_buffer_mut(|buf| buf.text = GapBuffer::from(text));
    (ctx, env)
}

fn keys(sequence: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
    for event in parse_key_sequence(sequence).expect("key sequence") {
        ctx.handle_key_event(event, env);
    }
}

fn text(ctx: &Ctx) -> String {
    ctx.with_current_buffer(|buf| buf.text.to_string())
}

#[test]
fn marking_both_directions_replaces_unicode_selections_in_one_undo() {
    let (ctx, env) = editor("città e città e città");
    run("(goto-char 9)", &ctx, &env);
    keys("C-c m n", &ctx, &env);
    keys("C-c m p", &ctx, &env);
    assert_eq!(
        run("(length (buffer-get 'mc--ranges))", &ctx, &env),
        LispExp::number(3.0)
    );
    keys("C-u 2 x", &ctx, &env);
    assert_eq!(text(&ctx), "xx e xx e xx");
    keys("C-x u", &ctx, &env);
    assert_eq!(text(&ctx), "città e città e città");
    assert!(run("(minor-mode-p 'multiple-cursors-mode)", &ctx, &env).is_nil());
    ctx.run_named_command("redo", &env);
    assert_eq!(text(&ctx), "xx e xx e xx");
}

#[test]
fn line_cursors_clamp_to_empty_lines_and_paste_normalized_text() {
    let (ctx, env) = editor("abc\n\nzxy\nexcluded");
    run("(progn (goto-char 2) (set-mark 9))", &ctx, &env);
    keys("C-c m l", &ctx, &env);
    assert!(!run("(virtual-text-at 4)", &ctx, &env).is_nil());
    ctx.handle_paste("!\r\n?".to_owned(), &env);
    assert_eq!(text(&ctx), "ab!\n?c\n!\n?\nzx!\n?y\nexcluded");
    keys("C-g", &ctx, &env);
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "ab!\n?xc\n!\n?\nzx!\n?y\nexcluded");
}

#[test]
fn mark_all_and_backspace_use_original_offsets_and_merge_duplicates() {
    let (ctx, env) = editor("aa aa aa");
    keys("C-c m a", &ctx, &env);
    keys("<right>", &ctx, &env);
    keys("C-u 4 <backspace>", &ctx, &env);
    assert_eq!(text(&ctx), "");
    assert!(run("(minor-mode-p 'multiple-cursors-mode)", &ctx, &env).is_nil());
    keys("z", &ctx, &env);
    assert_eq!(text(&ctx), "z");
}

#[test]
fn another_buffers_input_has_no_secondary_cursors() {
    let (ctx, env) = editor("same same");
    keys("C-c m a", &ctx, &env);
    run(
        "(progn (buffer-create \"other\") (switch-to-buffer \"other\"))",
        &ctx,
        &env,
    );
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "x");
    run("(switch-to-buffer \"*scratch*\")", &ctx, &env);
    keys("y", &ctx, &env);
    assert_eq!(text(&ctx), "y y");
}

#[test]
fn vertical_motion_keeps_distinct_cursors_that_land_on_the_same_line() {
    let (ctx, env) = editor("aaaaaa a!\na!bbbbbb");
    run("(progn (goto-char 7) (set-mark 9))", &ctx, &env);
    keys("C-c m a", &ctx, &env);
    keys("<down>", &ctx, &env);
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "aaaaaa a!\na!xbbbbbbx");
}

/// Runs each of STEPS, keys and the text they leave, from a buffer of TEXT
/// with point at its start.
fn steps(start: &str, steps: &[(&str, &str)]) -> (Ctx, Arc<Env<Ctx>>) {
    let (ctx, env) = editor(start);
    run("(goto-char 0)", &ctx, &env);
    for (sequence, expected) in steps {
        keys(sequence, &ctx, &env);
        assert_eq!(text(&ctx), *expected, "after {sequence}");
    }
    (ctx, env)
}

fn cursors(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> LispExp<Ctx> {
    run("(length (buffer-get 'mc--ranges))", ctx, env)
}

#[test]
fn shift_and_a_mark_select_at_every_cursor() {
    // Shift extends, and a move without it lets go.
    steps(
        "foo bar\nfoo baz",
        &[
            ("C-c m a <right> S-<right> S-<right> x", "foo xr\nfoo xz"),
            ("S-<left> <left> y", "fooy xr\nfooy xz"),
        ],
    );
    // C-<space>, then any motion, in either direction.
    steps(
        "foo bar\nfoo baz",
        &[
            ("C-c m a C-e C-<space> M-b x", "foo x\nfoo x"),
            ("C-<space> C-a y", "y\ny"),
        ],
    );
    // C-x C-x goes on from the other end.
    steps(
        "foo bar\nfoo baz",
        &[("C-c m a C-x C-x S-<right> x", "fx bar\nfx baz")],
    );
}

#[test]
fn a_kill_at_every_cursor_is_yanked_back_to_each_its_own() {
    let (ctx, env) = steps(
        "a one\na two\na three",
        &[
            ("C-c m a C-f C-k", "a \na \na "),
            ("C-a C-y <space>", "one a \ntwo a \nthree a "),
        ],
    );
    assert_eq!(
        run("(current-kill)", &ctx, &env),
        LispExp::string("one\ntwo\nthree".to_string())
    );
    // One edit, and so one undo.
    keys("C-x u C-x u C-x u", &ctx, &env);
    assert_eq!(text(&ctx), "a one\na two\na three");
    // To a cursor that killed nothing of it, the whole of it.
    keys("M-> <ret> C-y", &ctx, &env);
    assert_eq!(text(&ctx), "a one\na two\na three\none\ntwo\nthree");
}

#[test]
fn kills_in_a_row_go_on_at_each_cursor() {
    let (ctx, env) = steps(
        "k one two\nk six ten",
        &[
            ("C-c m a C-f M-d M-d", "k \nk "),
            ("C-y", "k one two\nk six ten"),
            ("M-<backspace> M-<backspace>", "k \nk "),
            ("C-y", "k one two\nk six ten"),
        ],
    );
    assert_eq!(run("(kill-ring-length)", &ctx, &env), LispExp::number(2.0));
}

#[test]
fn the_region_commands_take_every_selection() {
    steps(
        "one (a b)\ntwo (c d)",
        &[
            (
                "C-<space> C-<end> C-c m C-e C-<space> C-M-b M-w",
                "one (a b)\ntwo (c d)",
            ),
            ("C-a C-y <space>", "(a b) one (a b)\n(c d) two (c d)"),
            ("S-<end> C-w", "(a b) \n(c d) "),
            ("C-M-b C-M-k", " \n "),
        ],
    );
}

#[test]
fn the_commands_of_the_list_run_at_every_cursor() {
    let (ctx, env) = steps(
        "say  foo\nsay  bar",
        &[
            ("C-c m a <right> M-<space> M-c", "say Foo\nsay Bar"),
            ("C-b C-t", "say Foo\nsay Bra"),
        ],
    );
    // One the user adds, repeated by C-x z.
    run(
        "(progn (defcommand add-mark () nil \"Add a mark.\" (insert \"!\"))
                (push 'add-mark mc/cmds-to-run-for-all)
                (define-key nil \"<f9>\" 'add-mark))",
        &ctx,
        &env,
    );
    keys("C-g M-< C-c m a C-e <f9> C-x z", &ctx, &env);
    assert_eq!(text(&ctx), "say Foo!!\nsay Bra!!");
}

#[test]
fn a_command_failing_at_one_cursor_leaves_the_others_theirs() {
    steps("x (a)\nx )", &[("C-c m a <right> C-M-f !", "x (a)!\nx !)")]);
}

#[test]
fn vertical_motion_keeps_each_cursors_column_over_a_short_line() {
    let (ctx, env) = editor("abcdef\nabcdef\n\n\nabcdef\nabcdef");
    run("(progn (goto-char 4) (set-mark 13))", &ctx, &env);
    keys("C-c m l <down> <down> <down> <down> x", &ctx, &env);
    assert_eq!(text(&ctx), "abcdef\nabcdef\n\n\nabcdxef\nabcdxef");
}

#[test]
fn a_delimiter_typed_encloses_every_selection() {
    steps(
        "foo foo",
        &[
            ("C-c m a \"", "\"foo\" \"foo\""),
            ("!", "\"foo\"! \"foo\"!"),
            ("S-<left> (", "\"foo\"(!) \"foo\"(!)"),
            // With nothing selected it is typed alone.
            ("(", "\"foo\"((!) \"foo\"((!)"),
        ],
    );
    let (ctx, env) = editor("foo foo");
    run("(progn (goto-char 0) (electric-pair-mode -1))", &ctx, &env);
    keys("C-c m a (", &ctx, &env);
    assert_eq!(text(&ctx), "( (");
}

#[test]
fn occurrences_are_skipped_and_taken_away() {
    let (ctx, env) = steps("a a a a", &[("C-c m n C-c m N C-c m N b", "b a a b")]);
    assert_eq!(cursors(&ctx, &env), LispExp::number(2.0));
    // The first, on its own, moves on.
    steps("a a a a", &[("C-c m N C-c m n b", "a b b a")]);
    let (ctx, env) = editor("a a a a");
    run("(goto-char 6)", &ctx, &env);
    keys("C-c m p C-c m P b", &ctx, &env);
    assert_eq!(text(&ctx), "a b a b");
    // Back by one, the primary too, down to one cursor.
    steps("a a a a", &[("C-c m a C-c m u C-c m U b", "a b b a")]);
    // What is typed at one cursor goes beside its selection.
    let (ctx, env) = steps("a a", &[("C-c m n C-c m U b", "a ab")]);
    assert!(run("(minor-mode-p 'multiple-cursors-mode)", &ctx, &env).is_nil());
}

#[test]
fn the_lines_of_the_region_are_edited_at_both_ends() {
    let (ctx, env) = editor("  one\ntwo\n\nthree\nno");
    run("(progn (goto-char 1) (set-mark 17))", &ctx, &env);
    keys("C-c m C-a - C-g", &ctx, &env);
    assert_eq!(text(&ctx), "-  one\n-two\n-\n-three\nno");
    run("(progn (goto-char 1) (set-mark 20))", &ctx, &env);
    keys("C-c m C-e ;", &ctx, &env);
    assert_eq!(text(&ctx), "-  one;\n-two;\n-;\n-three;\nno");
}

#[test]
fn all_in_the_region_asks_for_the_text() {
    let (ctx, env) = editor("ab ab ab ab");
    run("(progn (goto-char 3) (set-mark 9))", &ctx, &env);
    keys("C-c m r b <ret> x", &ctx, &env);
    assert_eq!(text(&ctx), "ab ax ax ab");
}

#[test]
fn numbers_count_from_the_argument() {
    steps(
        "x x x",
        &[("C-c m a C-c m i", "0 1 2"), ("M-9 C-c m i", "09 110 211")],
    );
}

#[test]
fn a_command_for_one_cursor_is_not_taken_from_another_buffer() {
    let (ctx, env) = editor("one two\none six");
    run("(goto-char 0)", &ctx, &env);
    keys("C-c m a C-g M-u", &ctx, &env);
    assert_eq!(text(&ctx), "one TWO\none six");
}
