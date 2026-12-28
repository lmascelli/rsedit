//! The scan checkpoints: that a scan resuming from one reaches the answer a
//! scan from the top reaches, checked over a whole file at many positions;
//! that after an edit only the checkpoints above it are offered, until a scan
//! comes to those below; and that a turn computed against text, a mode or a
//! table that has since moved on is refused.
//!
//! Design: `doc/architettura-editor.typ, <cache-testo>`.
#[cfg(test)]
mod tests {
    use crate::buffer::BufferTrait;
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::buffer::scan::{LINES_PER_CHECKPOINT, ScanCache};
    use crate::buffer::splice::{Edit, Splice};
    use crate::editor::{EditorState, create_global_env};
    use crate::modes::{
        SyntaxTable,
        sexp::{self, Resume},
    };
    use crate::work::Place;
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::time::Duration;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/indent.lisp"),
            include_str!("../../lisp/languages/rust-mode.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    /// A rust-mode buffer holding `source`, set without going through `insert`.
    fn rust_buffer(name: &str, source: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!(r#"(buffer-create "{name}" 'rust-mode) (switch-to-buffer "{name}")"#),
            env,
            ctx,
        );
        ctx.with_current_buffer_mut(|buf| {
            buf.text = GapBuffer::from(source);
            buf.text.cursor_move(0, 0);
            buf.version += 1;
        })
    }

    /// Let the prescanner checkpoint the buffer, the way the editor does: by
    /// running its WorkManager, which in a test runs only when told to. A
    /// second of it, on a clock that moves when it is told to, is more than
    /// the event delay and every turn the prescanner asks for.
    fn warm(ctx: &Ctx, name: &str) {
        ctx.work().run_for(ctx, Duration::from_secs(1));
        assert!(
            ctx.prescan_turn_for(name).is_none(),
            "{name} never finished prescanning"
        );
    }

    /// A file long enough to hold several checkpoints, with every construct
    /// that makes the scan stateful crossing lines: a string with brackets in
    /// it, a block comment, a raw string, a character literal.
    fn source() -> String {
        let mut out = String::new();
        out.push_str("fn main() {\n");
        for n in 0..40 {
            out.push_str(&format!(
                "    // block {n}\n    if a[{n}] {{\n        let s = \"a ( b {n}\";\n        let c = '\\'';\n        f(s, c);\n    }}\n"
            ));
            if n % 7 == 0 {
                out.push_str(&format!(
                    "    /* a comment\n       over {n} lines\n       with ) in it */\n"
                ));
            }
            if n % 11 == 0 {
                out.push_str(&format!(
                    "    let raw = r#\"unbalanced ( and \" quotes {n}\n       still inside\n    \"#;\n"
                ));
            }
        }
        out.push_str("}\n");
        out
    }

    // ----------------------------------------------------------------
    // The property everything else exists to keep
    // ----------------------------------------------------------------

    #[test]
    fn a_resumed_scan_answers_exactly_what_a_scan_from_the_top_answers() {
        let (ctx, env) = editor();
        let text = source();
        rust_buffer("big", &text, &env, &ctx);
        warm(&ctx, "big");

        let table = ctx.syntax_table("rust-mode");
        ctx.with_buffer("big", |buf| {
            let mut resumed = 0;
            // A stride that is not a factor of anything, so the positions tried are
            // not all at the same place in a line or a construct.
            for pos in (0..buf.text.len()).step_by(37) {
                let shortcut = buf.scan_resume(pos, &table);
                let shortcut = shortcut.as_ref();
                if shortcut.is_some() {
                    resumed += 1;
                }
                assert_eq!(
                    sexp::context_at(&buf.text, &table, shortcut, pos),
                    sexp::context_at(&buf.text, &table, None, pos),
                    "the context at {pos} must not depend on where the scan started"
                );
                assert_eq!(
                    sexp::enclosing(&buf.text, &table, shortcut, pos),
                    sexp::enclosing(&buf.text, &table, None, pos),
                    "the enclosing list at {pos} must not depend on where the scan started"
                );
                assert_eq!(
                    sexp::forward(&buf.text, &table, shortcut, pos, 1),
                    sexp::forward(&buf.text, &table, None, pos, 1),
                    "forward-sexp from {pos} must not depend on where the scan started"
                );
            }
            assert!(
                resumed > 0,
                "the test proves nothing unless some of those scans actually resumed"
            );
        })
        .expect("big")
    }

    #[test]
    fn a_checkpoint_taken_inside_a_string_resumes_inside_it() {
        // The case a cache over a stateful lexer gets wrong: the state at a
        // line boundary is only interesting when it is not the base state.
        let (ctx, env) = editor();
        let mut text = String::from("fn main() {\n");
        // A string long enough that a checkpoint lands in the middle of it.
        text.push_str("    let s = \"");
        for n in 0..(LINES_PER_CHECKPOINT * 2) {
            text.push_str(&format!("line {n} with ) and }} inside\n"));
        }
        text.push_str("\";\n}\n");
        rust_buffer("str", &text, &env, &ctx);
        warm(&ctx, "str");

        let table = ctx.syntax_table("rust-mode");
        ctx.with_buffer("str", |buf| {
            let inside = buf.text.cursor_2d_to_1d(LINES_PER_CHECKPOINT + 3, 2);
            let found = sexp::context_at(
                &buf.text,
                &table,
                buf.scan_resume(inside, &table).as_ref(),
                inside,
            );
            assert!(
                found.string_start.is_some(),
                "a position deep inside the string is inside the string"
            );
            assert_eq!(
                found,
                sexp::context_at(&buf.text, &table, None, inside),
                "and the resumed answer is the answer"
            );
            assert_eq!(
                sexp::context_at(
                    &buf.text,
                    &table,
                    buf.scan_resume(buf.text.len(), &table).as_ref(),
                    buf.text.len()
                ),
                sexp::context_at(&buf.text, &table, None, buf.text.len()),
                "and the file still balances the same way at the end"
            );
        })
        .expect("str")
    }

    #[test]
    fn the_checkpoints_actually_move_the_start_of_the_scan() {
        // Without this the equivalence test above could pass by never using a
        // checkpoint at all.
        let (ctx, env) = editor();
        rust_buffer("moved", &source(), &env, &ctx);
        warm(&ctx, "moved");

        let table = ctx.syntax_table("rust-mode");
        ctx.with_buffer("moved", |buf| {
            let end = buf.text.len();
            let resume = buf
                .scan_resume(end, &table)
                .expect("a warm cache has a checkpoint");
            assert!(
                resume.offset() > 0,
                "a scan asked about the end of the file starts well down it"
            );
            let line = buf.text.cursor_1d_to_2d(resume.offset()).0;
            assert!(
                buf.text.line_count() - line <= LINES_PER_CHECKPOINT + 1,
                "and within one checkpoint interval of the question"
            );
        })
        .expect("moved")
    }

    // ----------------------------------------------------------------
    // What an edit does to it
    // ----------------------------------------------------------------

    #[test]
    fn an_edit_keeps_the_checkpoints_above_it_and_the_rest_wait_for_a_scan() {
        let (ctx, env) = editor();
        rust_buffer("edited", &source(), &env, &ctx);
        warm(&ctx, "edited");

        let before = ctx
            .with_buffer("edited", |b| b.scan.lock().checkpoints())
            .expect("the buffer is there");
        assert!(
            before >= 3,
            "the fixture needs several checkpoints, got {before}"
        );

        // An edit three checkpoints down.
        let at = ctx
            .with_buffer("edited", |buf| {
                buf.text.cursor_2d_to_1d(3 * LINES_PER_CHECKPOINT + 1, 0)
            })
            .expect("the buffer is there");
        run(&format!("(goto-char {at}) (self-insert \"x\")"), &env, &ctx);

        let checkpoints = || {
            ctx.with_buffer("edited", |buf| buf.scan.lock().checkpoints())
                .expect("the buffer is there")
        };
        assert_eq!(
            checkpoints(),
            3,
            "the three checkpoints at or above the edited line survive it"
        );
        ctx.prescan_one_turn().expect("a turn to do");
        assert_eq!(checkpoints(), before, "and one turn finds the rest hold");
    }

    #[test]
    fn an_edit_does_not_leave_a_stale_answer_behind() {
        // The bug this whole arrangement could have: typing a `(` and being
        // told the buffer still balances, because the answer came from before
        // the keystroke.
        let (ctx, env) = editor();
        rust_buffer("stale", &source(), &env, &ctx);
        warm(&ctx, "stale");

        let table = ctx.syntax_table("rust-mode");
        let depth_before = ctx
            .with_buffer("stale", |buf| {
                let end = buf.text.len();
                sexp::context_at(
                    &buf.text,
                    &table,
                    buf.scan_resume(end, &table).as_ref(),
                    end,
                )
                .depth
            })
            .expect("the buffer is there");
        assert_eq!(depth_before, 0, "the fixture balances to begin with");

        // An opener near the top, above every checkpoint but the first.
        let at = ctx
            .with_buffer("stale", |buf| buf.text.cursor_2d_to_1d(2, 0))
            .expect("the buffer is there");
        run(&format!("(goto-char {at}) (self-insert \"(\")"), &env, &ctx);

        let depth = ctx
            .with_buffer("stale", |buf| {
                let end = buf.text.len();
                sexp::context_at(
                    &buf.text,
                    &table,
                    buf.scan_resume(end, &table).as_ref(),
                    end,
                )
                .depth
            })
            .expect("the buffer is there");
        assert_eq!(
            depth, 1,
            "the new opener is seen, whatever the cache had worked out before it"
        );
    }

    /// Undo is an edit too, though it reaches the text below the doors every
    /// other edit goes through: the checkpoints below what it changed are not
    /// offered.
    #[test]
    fn an_undo_does_not_leave_a_stale_answer_behind() {
        let (ctx, env) = editor();
        rust_buffer("undone", &source(), &env, &ctx);
        let table = ctx.syntax_table("rust-mode");
        let depth_at_end = |ctx: &Ctx| {
            ctx.with_buffer("undone", |buf| {
                let end = buf.text.len();
                sexp::context_at(
                    &buf.text,
                    &table,
                    buf.scan_resume(end, &table).as_ref(),
                    end,
                )
                .depth
            })
            .expect("the buffer is there")
        };

        // An opener near the top, and the whole file checkpointed with it in.
        let at = ctx
            .with_buffer("undone", |buf| buf.text.cursor_2d_to_1d(2, 0))
            .expect("the buffer is there");
        run(&format!("(goto-char {at}) (self-insert \"(\")"), &env, &ctx);
        warm(&ctx, "undone");
        assert_eq!(depth_at_end(&ctx), 1, "the opener is open at the end");

        run("(undo)", &env, &ctx);

        assert_eq!(depth_at_end(&ctx), 0, "taken back, the file balances again");
    }

    // ----------------------------------------------------------------
    // What the prescanner refuses to store
    // ----------------------------------------------------------------

    #[test]
    fn a_turn_whose_text_moved_on_is_thrown_away() {
        let (ctx, env) = editor();
        rust_buffer("moved-on", &source(), &env, &ctx);
        let turn = ctx
            .prescan_turn_for("moved-on")
            .expect("a cold buffer has work");
        let scanned = turn.run();
        assert!(
            !scanned.is_empty(),
            "the fixture is long enough to checkpoint"
        );

        // The text changes between the scanning and the storing -- which is the
        // only moment the rule is about, and why the two are separate calls.
        run("(goto-char 0) (self-insert \"(\")", &env, &ctx);
        ctx.store_prescan(&turn, scanned);

        assert_eq!(
            ctx.with_buffer("moved-on", |b| b.scan.lock().checkpoints()),
            Some(0),
            "nothing computed from the old text was kept"
        );
    }

    /// Puts a buffer into another mode by setting the field alone, without
    /// what `change_major_mode` drops and emits: what is left to refuse a turn
    /// taken under the old mode is the check where the turn is stored.
    fn remode(ctx: &Ctx, name: &str, mode: &str) {
        ctx.with_buffer_mut(name, |b| b.current_mode = mode.to_string())
            .expect("the buffer is there");
    }

    #[test]
    fn a_turn_whose_mode_moved_on_is_thrown_away() {
        // A checkpoint is a state reached under one syntax table. Under another
        // it is not a shortcut but a wrong answer with a plausible shape.
        let (ctx, env) = editor();
        run("(make-mode 'other-mode)", &env, &ctx);
        rust_buffer("remoded", &source(), &env, &ctx);
        let turn = ctx
            .prescan_turn_for("remoded")
            .expect("a cold buffer has work");
        let scanned = turn.run();
        assert!(
            !scanned.is_empty(),
            "the fixture is long enough to checkpoint"
        );

        remode(&ctx, "remoded", "other-mode");
        ctx.store_prescan(&turn, scanned);

        assert_eq!(
            ctx.with_buffer("remoded", |b| b.scan.lock().checkpoints()),
            Some(0),
            "nothing computed under the old table was kept"
        );
    }

    #[test]
    fn a_cache_from_another_mode_is_not_offered_as_a_shortcut() {
        let (ctx, env) = editor();
        run("(make-mode 'plain-mode)", &env, &ctx);
        rust_buffer("switched", &source(), &env, &ctx);
        warm(&ctx, "switched");
        let table = ctx.syntax_table("rust-mode");
        assert!(
            {
                ctx.with_buffer("switched", |buf| {
                    buf.scan_resume(buf.text.len(), &table).is_some()
                })
                .expect("edited")
            },
            "there is a shortcut to lose in the first place"
        );

        remode(&ctx, "switched", "plain-mode");
        let table = ctx.syntax_table("plain-mode");
        ctx.with_buffer("switched", |buf| {
            assert!(
                buf.scan_resume(buf.text.len(), &table).is_none(),
                "the mode changed, so what was worked out under the old one is refused"
            );
        })
        .expect("switched")
    }

    // ----------------------------------------------------------------
    // What a change of syntax table does to it
    // ----------------------------------------------------------------

    #[test]
    fn every_change_to_a_table_is_a_new_edition() {
        let default = SyntaxTable::default();
        assert_eq!(
            default.edition(),
            SyntaxTable::default().edition(),
            "two default tables are the same table"
        );
        assert_eq!(
            default.clone().edition(),
            default.edition(),
            "and so is a copy"
        );
        let mut changed = default.clone();
        changed.set_pairs("<>");
        let first = changed.edition();
        assert_ne!(first, default.edition());
        changed.set_char_quote(Some('\''));
        assert_ne!(
            changed.edition(),
            first,
            "each change is an edition of its own"
        );
        let mut other = SyntaxTable::default();
        other.set_pairs("<>");
        assert_ne!(
            other.edition(),
            first,
            "an edition names one table's history: the same change to another is another"
        );
    }

    #[test]
    fn a_syntax_table_change_retires_the_checkpoints_taken_with_the_old_one() {
        // The text and the mode stay the same: only the table moves, and every
        // checkpoint would look as good as new.
        let (ctx, env) = editor();
        // A `<` the new table will open a list at, and never close.
        let text = format!("const A: bool = 1 < 2;\n{}", source());
        rust_buffer("retabled", &text, &env, &ctx);
        warm(&ctx, "retabled");
        let old = ctx.syntax_table("rust-mode");

        run(r#"(set-syntax-pairs 'rust-mode "<>")"#, &env, &ctx);
        let new = ctx.syntax_table("rust-mode");
        assert_ne!(old.edition(), new.edition());
        ctx.with_buffer("retabled", |buf| {
            let end = buf.text.len();
            assert!(
                buf.scan_resume(end, &new).is_none(),
                "nothing taken with the old table is offered to a scan with the new one"
            );
            assert_eq!(
                sexp::context_at(&buf.text, &new, None, end).depth,
                1,
                "and with the new one the file no longer balances"
            );
        })
        .expect("retabled");

        // `syntax-changed` woke the prescanner, which scans again.
        warm(&ctx, "retabled");
        ctx.with_buffer("retabled", |buf| {
            let end = buf.text.len();
            let shortcut = buf.scan_resume(end, &new);
            let shortcut = shortcut.as_ref();
            assert!(
                shortcut.is_some(),
                "the new table has checkpoints of its own"
            );
            assert_eq!(
                sexp::context_at(&buf.text, &new, shortcut, end),
                sexp::context_at(&buf.text, &new, None, end),
                "which answer what a scan from the top answers"
            );
        })
        .expect("retabled");
    }

    #[test]
    fn the_prescanner_sleeps_once_every_buffer_is_scanned() {
        // Woken by changes rather than by a clock: with nothing behind, it
        // waits, and running the editor's work takes no step at all.
        let (ctx, env) = editor();
        rust_buffer("idle", &source(), &env, &ctx);
        warm(&ctx, "idle");
        let prescanner = ctx
            .work()
            .jobs()
            .into_iter()
            .find(|job| job.name == "prescanner")
            .expect("the editor runs a prescanner");
        assert_eq!(prescanner.place, Place::Waiting);
        let steps = prescanner.steps;
        ctx.work().run_for(&ctx, Duration::from_secs(10));
        let after = ctx
            .work()
            .jobs()
            .into_iter()
            .find(|job| job.name == "prescanner")
            .map(|job| job.steps);
        assert_eq!(
            after,
            Some(steps),
            "ten idle seconds, and not one step of its own"
        );
    }

    // ----------------------------------------------------------------
    // The cache's own arithmetic
    // ----------------------------------------------------------------

    #[test]
    fn invalidating_keeps_the_checkpoint_entering_the_edited_line() {
        // The asymmetry worth a test of its own: a checkpoint *entering* line L
        // was computed from the text strictly above L, which an edit on L did
        // not touch.
        let (ctx, env) = editor();
        rust_buffer("exact", &source(), &env, &ctx);
        warm(&ctx, "exact");
        let at = ctx
            .with_buffer("exact", |buf| {
                assert!(buf.scan.lock().checkpoints() >= 2);
                buf.text.cursor_2d_to_1d(2 * LINES_PER_CHECKPOINT, 0)
            })
            .expect("the buffer is there");
        run(&format!("(goto-char {at}) (self-insert \"x\")"), &env, &ctx);
        assert_eq!(
            ctx.with_buffer("exact", |b| b.scan.lock().checkpoints()),
            Some(2),
            "the checkpoint entering the edited line is one of the survivors"
        );
    }

    #[test]
    fn a_checkpoint_above_the_last_is_refused() {
        // Each carries on from the one before it, and what is above the last
        // was scanned already.
        let table = SyntaxTable::default();
        let mut cache = ScanCache::default();
        cache.reset(1, "rust-mode", table.edition());
        let text = GapBuffer::from("(a (b c))");
        let scan = sexp::Scan::<GapBuffer>::begin(&text, &table, 0, None, 1);
        assert!(cache.record(0, scan.snapshot()).is_err(), "the top");
        assert!(cache.record(64, scan.snapshot()).is_ok());
        assert!(cache.record(64, scan.snapshot()).is_err(), "there already");
        assert!(cache.record(10, scan.snapshot()).is_err(), "above it");
        assert!(cache.record(128, scan.snapshot()).is_ok());
        assert_eq!(cache.checkpoints(), 2);
    }

    #[test]
    fn a_checkpoint_from_before_an_edit_goes_once_the_scan_is_past_it() {
        let table = SyntaxTable::default();
        let edition = table.edition();
        let mut cache = ScanCache::default();
        cache.reset(1, "rust-mode", edition);
        let text = GapBuffer::from("(a (b c))");
        let scan = sexp::Scan::<GapBuffer>::begin(&text, &table, 0, None, 1);
        for line in [64, 128, 192] {
            assert!(cache.record(line, scan.snapshot()).is_ok());
        }
        // A letter typed on the first of 200 lines.
        let splice = |head, tail, added| Splice {
            head,
            tail,
            before: head + tail + 1 - added,
            after: head + tail + 1,
        };
        let edit = Edit {
            chars: splice(3, 1000, 1),
            lines: splice(0, 199, 0),
        };
        cache.edited(2, &edit);
        assert_eq!(cache.checkpoints(), 0);
        assert!(cache.record(150, scan.snapshot()).is_ok());
        assert_eq!(cache.checkpoints(), 1);
        let frontier = cache.frontier_for("rust-mode", 2, edition);
        assert_eq!(frontier.lines(1000), [192]);
    }

    #[test]
    fn a_cache_from_another_version_offers_nothing() {
        let table = SyntaxTable::default();
        let mut cache = ScanCache::default();
        cache.reset(1, "rust-mode", table.edition());
        let text = GapBuffer::from("(a (b c))");
        let scan = sexp::Scan::<GapBuffer>::begin(&text, &table, 0, None, 1);
        cache
            .record(64, scan.snapshot())
            .expect("the first checkpoint");
        let edition = table.edition();
        assert!(cache.resume_for("rust-mode", 1, edition, 1000).is_some());
        assert!(
            cache.resume_for("rust-mode", 2, edition, 1000).is_none(),
            "another version describes other text"
        );
        assert!(
            cache.resume_for("other-mode", 1, edition, 1000).is_none(),
            "another mode reads it with another table"
        );
        let mut changed = table.clone();
        changed.set_pairs("<>");
        assert!(
            cache
                .resume_for("rust-mode", 1, changed.edition(), 1000)
                .is_none(),
            "and so does another edition of the same mode's table"
        );
    }

    #[test]
    fn a_checkpoint_beyond_the_question_is_ignored() {
        // The guard that makes a stale or ill-fitting snapshot cost a full scan
        // rather than a wrong answer.
        let text = GapBuffer::from("(a (b c)) (d)");
        let table = SyntaxTable::default();
        let mut ahead = sexp::Scan::<GapBuffer>::begin(&text, &table, 0, None, 1);
        ahead.run_to(11);
        let snapshot = ahead.snapshot();
        assert!(snapshot.offset() >= 11);
        // Asked about position 3, offered a snapshot from position 11.
        let scan = sexp::Scan::<GapBuffer>::begin(&text, &table, 3, Some(&snapshot), 1);
        assert_eq!(
            scan.offset(),
            0,
            "a snapshot from beyond the question is refused, and the scan starts at the top"
        );
    }

    // ----------------------------------------------------------------
    // The queries keep the checkpoints they pass
    // ----------------------------------------------------------------

    /// The checkpoints NAME's cache holds, of a text not edited since.
    fn kept(ctx: &Ctx, name: &str) -> Vec<Resume> {
        let table = ctx.syntax_table("rust-mode");
        ctx.with_buffer(name, |buf| {
            let cache = buf.scan.lock();
            (1..=cache.checkpoints())
                .map(|n| {
                    let line = n * LINES_PER_CHECKPOINT;
                    cache
                        .resume_for(&buf.current_mode, buf.version, table.edition(), line)
                        .expect("a checkpoint")
                })
                .collect()
        })
        .expect("the buffer")
    }

    #[test]
    fn a_query_past_the_frontier_keeps_what_the_prescanner_would_have() {
        // Before, the scan a query made from the frontier to its position was
        // thrown away, and the next key made it again, until the prescanner
        // got there: on a large file, seconds of keys.
        let (ctx, env) = editor();
        let text = source().repeat(4);
        rust_buffer("prescanned", &text, &env, &ctx);
        warm(&ctx, "prescanned");
        rust_buffer("queried", &text, &env, &ctx);
        assert_eq!(kept(&ctx, "queried").len(), 0);

        let end = text.len();
        run(&format!("(syntax-ppss {end})"), &env, &ctx);
        let queried = kept(&ctx, "queried");
        assert!(queried.len() >= 4, "only {} kept", queried.len());
        assert_eq!(queried, kept(&ctx, "prescanned"));
        assert!(
            ctx.prescan_turn_for("queried").is_none(),
            "the prescanner has nothing left to do"
        );
    }

    #[test]
    fn a_query_inside_the_frontier_keeps_nothing_more_and_the_prescanner_carries_on() {
        let (ctx, env) = editor();
        let text = source().repeat(4);
        rust_buffer("half", &text, &env, &ctx);
        let middle = ctx
            .with_buffer("half", |buf| {
                buf.text.cursor_2d_to_1d(3 * LINES_PER_CHECKPOINT, 0)
            })
            .expect("the buffer");
        run(&format!("(syntax-ppss {middle})"), &env, &ctx);
        assert_eq!(kept(&ctx, "half").len(), 3);
        run("(syntax-ppss 10)", &env, &ctx);
        assert_eq!(kept(&ctx, "half").len(), 3);
        let turn = ctx.prescan_turn_for("half").expect("more to scan");
        assert_eq!(turn.first_line, 3 * LINES_PER_CHECKPOINT);
        assert_eq!(turn.lines[0], 4 * LINES_PER_CHECKPOINT);
    }

    #[test]
    fn queries_that_build_the_cache_answer_what_a_scan_from_the_top_answers() {
        let (ctx, env) = editor();
        let text = source().repeat(3);
        rust_buffer("scattered", &text, &env, &ctx);
        let table = ctx.syntax_table("rust-mode");
        ctx.with_buffer("scattered", |buf| {
            let len = buf.text.len();
            // Back and forth, so that a query comes both past the frontier and
            // inside it.
            for n in 0..300 {
                let pos = (n * 7919) % len;
                let resume = crate::jobs::prescan::scan_resume_catching_up(buf, pos, &table);
                let resume = resume.as_ref();
                assert_eq!(
                    sexp::context_at(&buf.text, &table, resume, pos),
                    sexp::context_at(&buf.text, &table, None, pos),
                    "the context at {pos}"
                );
                assert_eq!(
                    sexp::enclosing(&buf.text, &table, resume, pos),
                    sexp::enclosing(&buf.text, &table, None, pos),
                    "the enclosing list at {pos}"
                );
                assert_eq!(
                    sexp::forward(&buf.text, &table, resume, pos, 1),
                    sexp::forward(&buf.text, &table, None, pos, 1),
                    "forward-sexp from {pos}"
                );
            }
            assert!(buf.scan.lock().checkpoints() > 0);
        });
    }

    #[test]
    fn a_turn_scans_the_text_as_it_was_when_it_was_planned() {
        // With no lock held: the buffer can change, or go, meanwhile.
        let (ctx, env) = editor();
        rust_buffer("copied", &source(), &env, &ctx);
        let turn = ctx
            .prescan_turn_for("copied")
            .expect("a cold buffer has work");
        let before = turn.run();
        run("(erase-buffer)", &env, &ctx);
        assert_eq!(turn.run(), before);
    }

    #[test]
    fn a_turn_copies_as_far_as_the_scan_looks_ahead() {
        // Delimiters that span two lines, and a symbol that spans them all:
        // what a line is entered in depends on the text after its start.
        let lines = |odd: &str| {
            let mut text = String::new();
            for n in 0..1200 {
                // The last checkpoint of the first turn enters line 448.
                text.push_str(if n == 448 || n == 960 { odd } else { "(f x)" });
                text.push('\n');
            }
            text
        };
        for (table, text) in [
            (
                r#"(set-comment-syntax 'rust-mode '(("\n=begin" "\n=end")))"#,
                lines("=begin ("),
            ),
            (r#"(set-char-quote 'rust-mode "'")"#, lines("' (")),
            (
                r#"(set-syntax-entry 'rust-mode "\n" 'symbol)"#,
                lines("word").replace(['(', ')', ' '], ""),
            ),
        ] {
            let (ctx, env) = editor();
            run(table, &env, &ctx);
            rust_buffer("turns", &text, &env, &ctx);
            warm(&ctx, "turns");
            rust_buffer("whole", &text, &env, &ctx);
            run("(syntax-ppss (point-max))", &env, &ctx);
            let whole = kept(&ctx, "whole");
            assert_eq!(whole.len(), 1200 / LINES_PER_CHECKPOINT);
            assert_eq!(kept(&ctx, "turns"), whole, "{table}");
        }
    }

    #[test]
    fn the_prescanner_stores_while_a_command_reads_the_text() {
        // Storing took the buffer's write lock, so the prescanner waited for
        // any command reading the text -- a long scan at a key -- and the
        // command after it for the prescanner.
        let (ctx, env) = editor();
        rust_buffer("held", &source(), &env, &ctx);
        let (holding, held) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (stored, done) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let ctx = &ctx;
            scope.spawn(move || {
                ctx.with_buffer("held", |_| {
                    holding.send(()).expect("the test waits");
                    let _ = released.recv_timeout(Duration::from_secs(10));
                });
            });
            held.recv().expect("the reader started");
            scope.spawn(move || {
                let _ = stored.send(ctx.prescan_one_turn());
            });
            let turn = done.recv_timeout(Duration::from_secs(5));
            release.send(()).expect("the reader waits");
            assert!(
                turn.is_ok(),
                "a turn should be stored while the text is being read"
            );
        });
        assert!(!kept(&ctx, "held").is_empty());
    }
}
