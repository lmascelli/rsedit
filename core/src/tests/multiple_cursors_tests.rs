use crate::buffer::BufferTrait;
use crate::buffer::gap_buffer::GapBuffer;
use crate::editor::{EditorState, create_global_env};
use crate::input::{KeyModifiers, MouseButton, MouseEvent, MouseKind, parse_key_sequence};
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
    // The cursors stay, after the text that is back.
    assert_eq!(cursors(&ctx, &env), LispExp::number(3.0));
    ctx.run_named_command("redo", &env);
    assert_eq!(text(&ctx), "xx e xx e xx");
    keys("!", &ctx, &env);
    assert_eq!(text(&ctx), "xx! e xx! e xx!");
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
    run("(progn (goto-char 9) (set-mark 7))", &ctx, &env);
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
    keys("C-g M-> <ret> C-y", &ctx, &env);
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
        &[
            ("C-c m a C-c m i", "x0 x1 x2"),
            ("M-9 C-c m i", "x09 x110 x211"),
            ("C-u C-c m i", "x094 x1105 x2116"),
        ],
    );
    let (ctx, env) = editor("x x");
    run(
        "(progn (goto-char 0) (setq mc/insert-numbers-default 1))",
        &ctx,
        &env,
    );
    keys("C-c m a C-c m i", &ctx, &env);
    assert_eq!(text(&ctx), "x1 x2");
}

#[test]
fn a_command_for_one_cursor_is_not_taken_from_another_buffer() {
    let (ctx, env) = editor("one two\none six");
    run("(goto-char 0)", &ctx, &env);
    keys("C-c m a C-g C-g M-u", &ctx, &env);
    assert_eq!(text(&ctx), "one TWO\none six");
}

// ----------------------------------------------------------------
// As Emacs' multiple-cursors.el does, after its own scenarios
// ----------------------------------------------------------------

const SENTENCE: &str = "This text contains the word text twice";

/// Runs STEPS from TEXT with a cursor before each occurrence of MARKED, the
/// first the primary one.
fn at_each(marked: &str, start: &str, wanted: &[(&str, &str)]) -> (Ctx, Arc<Env<Ctx>>) {
    let (ctx, env) = editor(start);
    let at = start.find(marked).expect("marked");
    let at = start[..at].chars().count();
    run(
        &format!("(progn (goto-char {at}) (set-mark {}))", at + marked.chars().count()),
        &ctx,
        &env,
    );
    keys("C-c m a C-g", &ctx, &env);
    for (sequence, expected) in wanted {
        keys(sequence, &ctx, &env);
        assert_eq!(text(&ctx), *expected, "after {sequence}");
    }
    (ctx, env)
}

fn is_on(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> bool {
    !run("(minor-mode-p 'multiple-cursors-mode)", ctx, env).is_nil()
}

fn point(ctx: &Ctx) -> usize {
    ctx.with_current_buffer(|buf| buf.text.cursor_pos_1d())
}

/// Defines NAME, a command on <f9> that runs BODY.
fn command(name: &str, body: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
    run(
        &format!(
            "(progn (defcommand {name} () nil \"Do it.\" {body})
                    (define-key nil \"<f9>\" '{name}))"
        ),
        ctx,
        env,
    );
}

#[test]
fn quit_ends_the_selections_first_and_return_ends_the_cursors() {
    let (ctx, env) = at_each("text", SENTENCE, &[]);
    assert_eq!(cursors(&ctx, &env), LispExp::number(2.0));
    keys("C-g", &ctx, &env);
    assert!(!is_on(&ctx, &env));
    let (ctx, env) = at_each("text", SENTENCE, &[]);
    keys("<ret>", &ctx, &env);
    assert!(!is_on(&ctx, &env));
    assert_eq!(text(&ctx), SENTENCE);
    at_each("b", "ab\nab", &[("C-j", "a\nb\na\nb")]);
}

#[test]
fn with_nothing_selected_the_next_like_this_is_the_next_line() {
    let (ctx, env) = editor("aaa\nbbb\nccc");
    run("(goto-char 4)", &ctx, &env);
    ctx.run_named_command("mc/mark-next-like-this", &env);
    ctx.run_named_command("mc/mark-previous-like-this", &env);
    keys("C-f _", &ctx, &env);
    assert_eq!(text(&ctx), "a_aa\nb_bb\nc_cc");
    // As many as the count, past a short line, and no further than the last.
    let (ctx, env) = editor("aaa\n\nccc\nddd");
    run("(goto-char 2)", &ctx, &env);
    keys("C-u 2 C-c m C-n C-c m C-n C-c m C-n _", &ctx, &env);
    assert_eq!(text(&ctx), "aa_a\n_\ncc_c\ndd_d");
}

#[test]
fn a_negative_count_unmarks_and_zero_skips() {
    steps(
        "a a a a",
        &[("C-c m n M-0 C-c m n C-c m n M-- C-c m n b", "b a b a")],
    );
    let (ctx, env) = editor("a a a a");
    run("(goto-char 6)", &ctx, &env);
    keys("C-c m p M-0 C-c m p C-c m p M-- C-c m p b", &ctx, &env);
    assert_eq!(text(&ctx), "a b a b");
}

#[test]
fn occurrences_are_those_written_the_same() {
    steps("foo Foo foo", &[("C-c m a x", "x Foo x")]);
    steps("foo Foo foo", &[("C-c m n x", "x Foo x")]);
}

#[test]
fn whole_words_and_symbols_leave_the_others() {
    for (name, expected) in [
        ("mc/mark-all-symbols-like-this", "x x my-foo food"),
        ("mc/mark-all-words-like-this", "x x my-x food"),
        ("mc/mark-all-like-this", "x x my-x xd"),
    ] {
        let (ctx, env) = editor("foo foo my-foo food");
        run("(goto-char 0)", &ctx, &env);
        ctx.run_named_command(name, &env);
        keys("x", &ctx, &env);
        assert_eq!(text(&ctx), expected, "{name}");
    }
    let (ctx, env) = editor("foo food my-foo foo");
    run("(progn (goto-char 3) (set-mark 0))", &ctx, &env);
    ctx.run_named_command("mc/mark-next-symbol-like-this", &env);
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "x food my-foo x");
    let (ctx, env) = editor("foo food my-foo foo");
    run("(progn (goto-char 19) (set-mark 16))", &ctx, &env);
    ctx.run_named_command("mc/mark-previous-word-like-this", &env);
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "foo food my-x x");
}

const DEFUNS: &str = "(defun abc (ghi) (message ghi))\n\n(defun def (ghi) (message other-ghi))\n";

#[test]
fn dwim_marks_the_definition_then_the_buffer_then_every_text() {
    for (presses, expected) in [
        (1, DEFUNS.replacen("ghi", "x", 2)),
        (2, DEFUNS.replacen("ghi", "x", 3)),
        (3, DEFUNS.replace("ghi", "x")),
    ] {
        let (ctx, env) = editor(DEFUNS);
        ctx.with_current_buffer_mut(|buf| buf.current_mode = "risp-mode".to_string());
        run("(goto-char 12)", &ctx, &env);
        for _ in 0..presses {
            keys("C-c m d", &ctx, &env);
        }
        keys("x", &ctx, &env);
        assert_eq!(text(&ctx), expected, "pressed {presses} times");
    }
    // With lines selected, a text to mark in them.
    let (ctx, env) = editor("a b\na b");
    run("(progn (goto-char 7) (set-mark 0))", &ctx, &env);
    keys("C-c m d b <ret> x", &ctx, &env);
    assert_eq!(text(&ctx), "a x\na x");
}

#[test]
fn the_arrows_go_on_after_the_extended_command() {
    let (ctx, env) = steps(
        "a a a a a",
        &[("C-c m n C-g C-g", "a a a a a")],
    );
    run("(progn (goto-char 1) (set-mark 0))", &ctx, &env);
    // Marked, skipped, marked, taken away; any other key is itself again.
    keys("C-c m m <right> <down> <left> b", &ctx, &env);
    assert_eq!(text(&ctx), "b a b a a");
}

#[test]
fn matches_of_a_regexp_in_the_region_are_marked() {
    let (ctx, env) = editor("a1 b22 c333 d4");
    run("(progn (goto-char 11) (set-mark 0))", &ctx, &env);
    keys("C-c m C-r [ 0 - 9 ] + <ret> x", &ctx, &env);
    assert_eq!(text(&ctx), "ax bx cx d4");
}

#[test]
fn short_lines_are_filled_or_passed_over_as_asked() {
    for (argument, expected) in [
        ("", "helloyou\nyou\nthereyou"),
        ("M-1 ", "helloyou\n     you\nthereyou"),
        ("M-- ", "helloyou\n\nthereyou"),
    ] {
        let (ctx, env) = editor("hello\n\nthere");
        run("(progn (set-mark 5) (goto-char 12))", &ctx, &env);
        keys(&format!("{argument}C-c m l y o u"), &ctx, &env);
        assert_eq!(text(&ctx), expected, "with {argument}");
    }
    // Point's line is one of them even when point is at its start.
    let (ctx, env) = editor("ab\ncd\nef");
    run("(progn (set-mark 0) (goto-char 6))", &ctx, &env);
    keys("C-c m l -", &ctx, &env);
    assert_eq!(text(&ctx), "-ab\n-cd\n-ef");
}

#[test]
fn undo_keeps_the_cursors() {
    at_each(
        "text",
        SENTENCE,
        &[
            ("M-f M-<backspace>", "This  contains the word  twice"),
            ("C-x u", SENTENCE),
            ("!", "This text! contains the word text! twice"),
        ],
    );
}

#[test]
fn an_unknown_command_asks_and_remembers() {
    let (ctx, env) = at_each("text", SENTENCE, &[]);
    command("put-a", "(insert \"a\")", &ctx, &env);
    keys("<f9> y", &ctx, &env);
    assert_eq!(text(&ctx), "This atext contains the word atext twice");
    keys("<f9>", &ctx, &env);
    assert_eq!(text(&ctx), "This aatext contains the word aatext twice");
    assert_eq!(
        run("(session-value 'mc-commands)", &ctx, &env),
        run("'((\"put-a\" t))", &ctx, &env)
    );

    let (ctx, env) = at_each("text", SENTENCE, &[]);
    command("put-b", "(insert \"b\")", &ctx, &env);
    keys("<f9> n", &ctx, &env);
    keys("<f9>", &ctx, &env);
    assert_eq!(text(&ctx), "This bbtext contains the word text twice");
    // The others are still there, and C-: runs it at them.
    assert_eq!(cursors(&ctx, &env), LispExp::number(2.0));
    keys("C-: y", &ctx, &env);
    assert_eq!(text(&ctx), "This bbtext contains the word btext twice");

    let (ctx, env) = at_each("text", SENTENCE, &[]);
    run("(setq mc/always-run-for-all t)", &ctx, &env);
    command("put-c", "(insert \"c\")", &ctx, &env);
    keys("<f9> <f9>", &ctx, &env);
    assert_eq!(text(&ctx), "This cctext contains the word cctext twice");
}

#[test]
fn a_command_run_by_name_acts_at_every_cursor() {
    let (ctx, env) = at_each("text", SENTENCE, &[]);
    keys("( M-x f o r w a r d - w o r d <ret>", &ctx, &env);
    keys(")", &ctx, &env);
    assert_eq!(text(&ctx), "This (text) contains the word (text) twice");
    // One that changes nothing asks nothing.
    command("say-hello", "(message \"hello\")", &ctx, &env);
    keys("<f9> !", &ctx, &env);
    assert_eq!(text(&ctx), "This (text)! contains the word (text)! twice");
}

#[test]
fn a_search_is_refused_and_the_cursors_stay() {
    let (ctx, env) = at_each("text", SENTENCE, &[]);
    keys("C-s !", &ctx, &env);
    assert_eq!(text(&ctx), "This !text contains the word !text twice");
}

#[test]
fn yank_pop_gives_each_cursor_its_own_kill_before() {
    at_each(
        "text",
        SENTENCE,
        &[
            ("M-d C-f M-d", "This   the word  "),
            ("C-y", "This  contains the word  twice"),
            ("M-y", "This  text the word  text"),
        ],
    );
}

#[test]
fn a_character_is_zapped_to_and_quoted_at_every_cursor() {
    at_each(
        "text",
        "text/0 and text/11",
        &[("M-z /", "0 and 11"), ("C-q (", "(0 and (11"), ("C-y", "(text/0 and (text/11")],
    );
}

#[test]
fn what_the_cursors_killed_is_a_rectangle_afterwards() {
    at_each(
        "text",
        SENTENCE,
        &[(
            "M-f C-f C-<space> M-f M-w <ret> C-a C-k C-x r y",
            "contains\ntwice",
        )],
    );
}

#[test]
fn the_primary_cursor_goes_round_the_others() {
    let (ctx, env) = at_each("_", "1_34567_9", &[]);
    let mut seen = Vec::new();
    for sequence in ["C-v", "C-v", "C-v", "M-v", "M-v"] {
        keys(sequence, &ctx, &env);
        seen.push(point(&ctx));
    }
    assert_eq!(seen, [7, 1, 7, 1, 7]);
    assert_eq!(cursors(&ctx, &env), LispExp::number(2.0));
    run("(setq mc/cycle-looping-behaviour 'stop)", &ctx, &env);
    keys("C-v", &ctx, &env);
    assert_eq!(point(&ctx), 7);
}

#[test]
fn letters_go_on_after_z() {
    at_each("text", "text text text", &[("C-c m I", "atext btext ctext")]);
    at_each(
        "text",
        "text text text",
        &[("C-u 2 5 C-c m I", "ztext aatext abtext")],
    );
}

#[test]
fn selections_are_reversed_and_sorted() {
    let start = "This text contains the word text thrice (text here)";
    at_each(
        "text",
        start,
        &[(
            "M-f C-f C-<space> M-f C-c m R",
            "This text here the word text thrice (text contains)",
        )],
    );
    at_each(
        "text",
        start,
        &[(
            "M-f C-f C-<space> M-f C-c m s",
            "This text contains the word text here (text thrice)",
        )],
    );
    // With one cursor, the expression and the one below it.
    steps("(a b)\n(c)\n", &[("C-c m R !", "!(c)\n(a b)\n")]);
}

#[test]
fn the_cursors_are_lined_up() {
    let start = "One word\nAnother word";
    at_each("word", start, &[("C-c m |", "One     word\nAnother word")]);
    let (ctx, env) = at_each("word", start, &[]);
    ctx.run_named_command("mc/vertical-align", &env);
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "One xxxxword\nAnother word");
}

#[test]
fn a_rectangle_is_typed_over_and_leaves_its_cursors() {
    let (ctx, env) = editor("This is some text\nshort\nThis is more text");
    run("(goto-char 5)", &ctx, &env);
    // The line too short for both columns has none.
    keys("C-c m <space> M-f C-n C-n w a s", &ctx, &env);
    assert_eq!(text(&ctx), "This was some text\nshort\nThis was more text");
    assert_eq!(cursors(&ctx, &env), LispExp::number(2.0));
    keys("C-e !", &ctx, &env);
    assert_eq!(text(&ctx), "This was some text!\nshort\nThis was more text!");
    // On one line it is an ordinary selection; C-g ends all of it.
    let (ctx, env) = editor("some text\nsome text");
    run("(goto-char 9)", &ctx, &env);
    keys("C-c m <space> M-b C-w x", &ctx, &env);
    assert_eq!(text(&ctx), "some x\nsome text");
    keys("C-a C-c m <space> C-n C-g -", &ctx, &env);
    assert_eq!(text(&ctx), "some x\n-some text");
    assert!(run("(minor-mode-p 'rectangular-region-mode)", &ctx, &env).is_nil());
}

#[test]
fn the_lines_without_a_cursor_are_hidden_until_quit() {
    let start = "0\nline\n2\n3\nline\n5\n6\n7\n8\n9\n10\n11\nline\n13\n14\n15\n16";
    let (ctx, env) = at_each("line", start, &[]);
    keys("C-'", &ctx, &env);
    assert_eq!(
        run(
            "(mapcar (lambda (fold) (list (line-number-at-pos (fold-start fold) t)
                                          (line-number-at-pos (fold-end fold) t)))
                     (folds-in 0 (point-max) 'mc-hidden))",
            &ctx,
            &env
        ),
        run("'((7 10) (15 17))", &ctx, &env)
    );
    keys("C-g", &ctx, &env);
    assert!(run("(folds-in 0 (point-max) 'mc-hidden)", &ctx, &env).is_nil());
    assert_eq!(cursors(&ctx, &env), LispExp::number(3.0));
}

#[test]
fn a_session_leaves_no_marker_behind() {
    let (ctx, env) = at_each("text", SENTENCE, &[]);
    command("put-a", "(insert \"a\")", &ctx, &env);
    keys("M-f <next> C-x u <f9> n <f9> C-c m <space> C-f C-g C-g", &ctx, &env);
    assert!(run("(buffer-get 'mc--held)", &ctx, &env).is_nil());
    assert!(run("(buffer-get 'rrm--anchor)", &ctx, &env).is_nil());
}

/// Where the cursors are, as a Lisp list of the bounds of each.
fn bounds(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> LispExp<Ctx> {
    run(
        "(mapcar (lambda (range) (list (car range) (nth 1 range))) (buffer-get 'mc--ranges))",
        ctx,
        env,
    )
}

/// Goes to each of STOPS in TEXT, sets the mark at all but the last, and ends
/// the region there with C-g when QUIET.
fn marked(text: &str, stops: &[usize], quiet: bool) -> (Ctx, Arc<Env<Ctx>>) {
    let (ctx, env) = editor(text);
    for (i, stop) in stops.iter().enumerate() {
        run(&format!("(goto-char {stop})"), &ctx, &env);
        if i + 1 < stops.len() {
            keys(if quiet { "C-<space> C-g" } else { "C-<space>" }, &ctx, &env);
        }
    }
    (ctx, env)
}

const FRIEND: &str = "hello\nthere, my friend";

#[test]
fn popping_the_marks_leaves_a_cursor_at_each() {
    for quiet in [true, false] {
        let (ctx, env) = marked(FRIEND, &[0, 6], quiet);
        keys("C-c m C-<space>", &ctx, &env);
        assert_eq!(cursors(&ctx, &env), LispExp::number(2.0));

        let (ctx, env) = marked(FRIEND, &[0, 13, 16], quiet);
        keys("C-c m C-<space>", &ctx, &env);
        // Point is at the last mark, and the mark at the one before.
        assert_eq!(run("(point)", &ctx, &env), LispExp::number(13.0));
        assert_eq!(run("(mark)", &ctx, &env), LispExp::number(0.0));
        assert!(run("(use-region-p)", &ctx, &env).is_nil());
        keys("C-c m C-<space>", &ctx, &env);
        assert_eq!(cursors(&ctx, &env), LispExp::number(3.0));
        // All have a cursor: once more changes nothing.
        keys("C-c m C-<space>", &ctx, &env);
        assert_eq!(cursors(&ctx, &env), LispExp::number(3.0));
        keys("!", &ctx, &env);
        assert_eq!(text(&ctx), "!hello\nthere, !my !friend");
    }
}

#[test]
fn a_mark_at_point_is_passed_over_when_popping() {
    let (ctx, env) = marked(FRIEND, &[0, 13, 16, 16], true);
    keys("C-c m C-<space> C-c m C-<space>", &ctx, &env);
    assert_eq!(cursors(&ctx, &env), LispExp::number(3.0));
    let (ctx, env) = editor(FRIEND);
    keys("C-c m C-<space>", &ctx, &env);
    assert_eq!(cursors(&ctx, &env), LispExp::number(0.0));
}

#[test]
fn the_marks_follow_the_text_and_are_those_every_command_sets() {
    // The second mark is where C-y put it, and typing before both moves them.
    let (ctx, env) = editor("one two");
    run("(kill-new \"X\")", &ctx, &env);
    run("(goto-char 4)", &ctx, &env);
    keys("C-<space> C-g C-e C-y", &ctx, &env);
    run("(goto-char 0)", &ctx, &env);
    keys("a b C-c m C-<space> C-c m C-<space>", &ctx, &env);
    assert_eq!(bounds(&ctx, &env), run("'((2 2) (6 6) (9 9))", &ctx, &env));
}

#[test]
fn swapping_point_and_mark_and_a_session_add_no_marks() {
    let (ctx, env) = marked("foo foo foo", &[0, 4], true);
    keys("C-x C-x C-g C-x C-x C-g", &ctx, &env);
    assert_eq!(run("(length (buffer-get 'mc--marks))", &ctx, &env), LispExp::number(1.0));
    keys("C-c m a C-f <ret>", &ctx, &env);
    assert_eq!(run("(length (buffer-get 'mc--marks))", &ctx, &env), LispExp::number(1.0));
}

#[test]
fn only_so_many_marks_are_kept() {
    let stops: Vec<usize> = (0..40).collect();
    let (ctx, env) = marked(&"x".repeat(50), &stops, true);
    assert_eq!(run("(length (buffer-get 'mc--marks))", &ctx, &env), LispExp::number(17.0));
}

const PAGE: &str = "<!-- <b> -->\n<div class=\"a>b\"\n     id=x>\n  <br><b>one</b><img/>\n  <div>two</div>\n</div>";

#[test]
fn the_tags_of_an_element_are_renamed_together() {
    let at = |needle: &str, more: usize| PAGE.find(needle).unwrap() + more;
    let renamed = |from: &str, to: &str| PAGE.replace(from, to);
    let outer = renamed("<div class", "<X class").replace("\n</div>", "\n</X>");
    let bold = renamed("<b>one</b>", "<X>one</X>");
    let inner = renamed("<div>two</div>", "<X>two</X>");
    for (point, expected) in [
        (at("div class", 1), &outer), // in the name
        (at("id=x", 0), &outer),      // in the tag, on another line
        (at("\n</div>", 1), &outer),  // before the closing one
        (PAGE.len(), &outer),         // after it
        (at("<br>", 0) - 1, &outer),  // in the text between
        (at("<b>one", 0), &bold),
        (at("one", 1), &bold),
        (at("</b>", 3), &bold),
        (at("two", 0), &inner),
    ] {
        let (ctx, env) = editor(PAGE);
        run(&format!("(goto-char {point})"), &ctx, &env);
        keys("C-c m t X", &ctx, &env);
        assert_eq!(&text(&ctx), expected, "at {point}");
    }
    // One with no other, one in a comment, and no element at all.
    for point in [at("<br>", 2), at("<img", 2), at("<b> --", 1), 0] {
        let (ctx, env) = editor(PAGE);
        run(&format!("(goto-char {point})"), &ctx, &env);
        keys("C-c m t", &ctx, &env);
        assert_eq!(cursors(&ctx, &env), LispExp::number(0.0), "at {point}");
    }
}

#[test]
fn guessing_takes_the_pair_on_the_name_of_a_tag_in_a_page() {
    let source = "<b>b</b> <i>b</i>";
    let (ctx, env) = editor(source);
    run("(goto-char 1)", &ctx, &env);
    ctx.with_current_buffer_mut(|buf| buf.file_path = Some("page.html".into()));
    keys("C-c m d X", &ctx, &env);
    assert_eq!(text(&ctx), "<X>b</X> <i>b</i>");
    let (ctx, env) = editor(source);
    run("(goto-char 1)", &ctx, &env);
    keys("C-c m d X", &ctx, &env);
    assert_eq!(text(&ctx), "<X>X</X> <i>X</i>");
}

/// A left click with Meta on the cell (COLUMN, ROW).
fn meta_click(column: u16, row: u16, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
    let _ = ctx.snapshot(env, 80, 24);
    ctx.handle_mouse_event(
        MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers {
                alt: true,
                ..KeyModifiers::default()
            },
        },
        env,
    );
}

#[test]
fn help_says_what_a_click_runs() {
    let (ctx, env) = editor("one\ntwo\nthree");
    run("(setq mouse-mode t)", &ctx, &env);
    keys("C-h k", &ctx, &env);
    meta_click(1, 1, &ctx, &env);
    assert!(
        text(&ctx).contains("M-<mouse-1> runs mc/add-cursor-on-click"),
        "{}",
        text(&ctx)
    );
}

#[test]
fn a_click_with_meta_adds_a_cursor_and_another_takes_it_away() {
    let (ctx, env) = editor("one\ntwo\nthree");
    run("(setq mouse-mode t)", &ctx, &env);
    run("(goto-char 4)", &ctx, &env);
    meta_click(0, 0, &ctx, &env);
    meta_click(2, 2, &ctx, &env);
    assert_eq!(cursors(&ctx, &env), LispExp::number(3.0));
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "xone\nxtwo\nthxree");
    // On one that is there already, and past the end of a line.
    meta_click(1, 0, &ctx, &env);
    meta_click(40, 0, &ctx, &env);
    keys("y", &ctx, &env);
    assert_eq!(text(&ctx), "xoney\nxytwo\nthxyree");
}
