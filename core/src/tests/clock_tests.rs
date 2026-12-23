//! The time of day as Emacs Lisp reads it: the forms of a time, the zones,
//! and `format-time-string` checked against C's strftime, whose answers for
//! the dates below were taken from the C library of a Linux system.
//!
//! Design: `doc/architettura-editor.typ, <ora-del-giorno>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use risp::{Env, EvalError, LispExp, Parser, eval, write_readable};
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn answer(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let value =
            eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
        write_readable(&value).expect("a value that prints")
    }

    fn text(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match eval_str(src, env, ctx) {
            Ok(LispExp::String(text)) => text.to_string(),
            other => panic!("{src} answered {other:?}, not a string"),
        }
    }

    fn number(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> f64 {
        match eval_str(src, env, ctx) {
            Ok(LispExp::Number(n)) => n,
            other => panic!("{src} answered {other:?}, not a number"),
        }
    }

    fn now() -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("after the epoch")
            .as_secs_f64()
    }

    #[test]
    fn format_time_string_writes_what_strftime_writes() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let format = "%Y %m %d %H %M %S %y %C %b %B %a %A %j %e %p %I %l %k %u %w %U %W %V %G \
                      %g|%D|%F|%T|%R|%r|%c|%x|%X";
        for (time, expected) in [
            (
                0i64,
                "1970 01 01 00 00 00 70 19 Jan January Thu Thursday 001  1 AM 12 12  0 4 4 00 00 01 1970 70|01/01/70|1970-01-01|00:00:00|00:00|12:00:00 AM|Thu Jan  1 00:00:00 1970|01/01/70|00:00:00",
            ),
            (
                951782400,
                "2000 02 29 00 00 00 00 20 Feb February Tue Tuesday 060 29 AM 12 12  0 2 2 09 09 09 2000 00|02/29/00|2000-02-29|00:00:00|00:00|12:00:00 AM|Tue Feb 29 00:00:00 2000|02/29/00|00:00:00",
            ),
            (
                1234567890,
                "2009 02 13 23 31 30 09 20 Feb February Fri Friday 044 13 PM 11 11 23 5 5 06 06 07 2009 09|02/13/09|2009-02-13|23:31:30|23:31|11:31:30 PM|Fri Feb 13 23:31:30 2009|02/13/09|23:31:30",
            ),
            (
                4102444800,
                "2100 01 01 00 00 00 00 21 Jan January Fri Friday 001  1 AM 12 12  0 5 5 00 00 53 2099 99|01/01/00|2100-01-01|00:00:00|00:00|12:00:00 AM|Fri Jan  1 00:00:00 2100|01/01/00|00:00:00",
            ),
            (
                -3155760000,
                "1869 12 31 00 00 00 69 18 Dec December Fri Friday 365 31 AM 12 12  0 5 5 52 52 52 1869 69|12/31/69|1869-12-31|00:00:00|00:00|12:00:00 AM|Fri Dec 31 00:00:00 1869|12/31/69|00:00:00",
            ),
            (
                1609459199,
                "2020 12 31 23 59 59 20 20 Dec December Thu Thursday 366 31 PM 11 11 23 4 4 52 52 53 2020 20|12/31/20|2020-12-31|23:59:59|23:59|11:59:59 PM|Thu Dec 31 23:59:59 2020|12/31/20|23:59:59",
            ),
            (
                1609459200,
                "2021 01 01 00 00 00 21 20 Jan January Fri Friday 001  1 AM 12 12  0 5 5 00 00 53 2020 20|01/01/21|2021-01-01|00:00:00|00:00|12:00:00 AM|Fri Jan  1 00:00:00 2021|01/01/21|00:00:00",
            ),
            (
                1704067200,
                "2024 01 01 00 00 00 24 20 Jan January Mon Monday 001  1 AM 12 12  0 1 1 00 01 01 2024 24|01/01/24|2024-01-01|00:00:00|00:00|12:00:00 AM|Mon Jan  1 00:00:00 2024|01/01/24|00:00:00",
            ),
            (
                1735689600,
                "2025 01 01 00 00 00 25 20 Jan January Wed Wednesday 001  1 AM 12 12  0 3 3 00 00 01 2025 25|01/01/25|2025-01-01|00:00:00|00:00|12:00:00 AM|Wed Jan  1 00:00:00 2025|01/01/25|00:00:00",
            ),
            (
                1767225599,
                "2025 12 31 23 59 59 25 20 Dec December Wed Wednesday 365 31 PM 11 11 23 3 3 52 52 01 2026 26|12/31/25|2025-12-31|23:59:59|23:59|11:59:59 PM|Wed Dec 31 23:59:59 2025|12/31/25|23:59:59",
            ),
            // A leap year that begins on a Thursday has 53 weeks too.
            (
                1104494400,
                "2004 12 31 12 00 00 04 20 Dec December Fri Friday 366 31 PM 12 12 12 5 5 52 52 53 2004 04|12/31/04|2004-12-31|12:00:00|12:00|12:00:00 PM|Fri Dec 31 12:00:00 2004|12/31/04|12:00:00",
            ),
            (
                1104537600,
                "2005 01 01 00 00 00 05 20 Jan January Sat Saturday 001  1 AM 12 12  0 6 6 00 00 53 2004 04|01/01/05|2005-01-01|00:00:00|00:00|12:00:00 AM|Sat Jan  1 00:00:00 2005|01/01/05|00:00:00",
            ),
            (
                725760000,
                "1992 12 31 00 00 00 92 19 Dec December Thu Thursday 366 31 AM 12 12  0 4 4 52 52 53 1992 92|12/31/92|1992-12-31|00:00:00|00:00|12:00:00 AM|Thu Dec 31 00:00:00 1992|12/31/92|00:00:00",
            ),
            (
                1230768000,
                "2009 01 01 00 00 00 09 20 Jan January Thu Thursday 001  1 AM 12 12  0 4 4 00 00 01 2009 09|01/01/09|2009-01-01|00:00:00|00:00|12:00:00 AM|Thu Jan  1 00:00:00 2009|01/01/09|00:00:00",
            ),
            (
                -2208898741,
                "1900 01 02 01 00 59 00 19 Jan January Tue Tuesday 002  2 AM 01  1  1 2 2 00 01 01 1900 00|01/02/00|1900-01-02|01:00:59|01:00|01:00:59 AM|Tue Jan  2 01:00:59 1900|01/02/00|01:00:59",
            ),
        ] {
            assert_eq!(
                text(
                    &format!("(format-time-string \"{format}\" {time} t)"),
                    &env,
                    &ctx
                ),
                expected,
                "at {time}"
            );
        }
    }

    #[test]
    fn the_flags_widths_and_the_rest_of_the_conversions() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        for (src, expected) in [
            (r#"(format-time-string "%-d %-m %-H" 0 t)"#, "1 1 0"),
            (r#"(format-time-string "%_m|%_H|%_j" 0 t)"#, " 1| 0|  1"),
            (r#"(format-time-string "%0e|%010Y" 0 t)"#, "01|0000001970"),
            (
                r#"(format-time-string "%^a %^B %#p %#Z" 0 t)"#,
                "THU JANUARY am utc",
            ),
            (
                r#"(format-time-string "%P %10A|%-10A" 0 t)"#,
                "am   Thursday|Thursday",
            ),
            (
                r#"(format-time-string "%N|%3N|%6N" 1.5 t)"#,
                "500000000|500|500000",
            ),
            (r#"(format-time-string "%N" '(0 1 2 3) t)"#, "000002000"),
            (r#"(format-time-string "%s" 1234567890 t)"#, "1234567890"),
            (r#"(format-time-string "%s" 1234567890 3600)"#, "1234567890"),
            (
                r#"(format-time-string "%F %T|%N" -0.25 t)"#,
                "1969-12-31 23:59:59|750000000",
            ),
            (
                r#"(format-time-string "%Ey %Od %n%t%%" 0 t)"#,
                "70 01 \n\t%",
            ),
            (r#"(format-time-string "%q and %" 0 t)"#, "%q and %"),
            (r#"(format-time-string "plain" 0 t)"#, "plain"),
            (r#"(format-time-string "€ %Y" 0 t)"#, "€ 1970"),
        ] {
            assert_eq!(text(src, &env, &ctx), expected, "{src}");
        }
    }

    #[test]
    fn a_width_is_paid_for_before_it_is_filled() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        ctx.set_fuel_budget(1000);
        assert!(matches!(
            eval_str(r#"(format-time-string "%100000d" 0 t)"#, &env, &ctx),
            Err(EvalError::OutOfFuel)
        ));
        ctx.set_fuel_budget(1000);
        assert_eq!(
            text(r#"(format-time-string "%1000d" 0 t)"#, &env, &ctx).len(),
            1000
        );
    }

    #[test]
    fn zones_are_the_ones_emacs_takes() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let at = 1234567890;
        for (zone, expected) in [
            ("t", "2009-02-13 23:31:30 +0000 UTC"),
            ("\"UTC0\"", "2009-02-13 23:31:30 +0000 UTC"),
            ("19800", "2009-02-14 05:01:30 +0530 +0530"),
            ("-18000", "2009-02-13 18:31:30 -0500 -05"),
            ("-5415", "2009-02-13 22:01:15 -0130 -013015"),
            ("'(32400 \"JST\")", "2009-02-14 08:31:30 +0900 JST"),
            ("'(3600)", "2009-02-14 00:31:30 +0100 +01"),
            ("\"JST-9\"", "2009-02-14 08:31:30 +0900 JST"),
            ("\"EST5\"", "2009-02-13 18:31:30 -0500 EST"),
            ("\"<+0530>-5:30\"", "2009-02-14 05:01:30 +0530 +0530"),
        ] {
            assert_eq!(
                text(
                    &format!("(format-time-string \"%F %T %z %Z\" {at} {zone})"),
                    &env,
                    &ctx
                ),
                expected,
                "zone {zone}"
            );
        }
        for (src, expected) in [
            (
                r#"(format-time-string "%:z %::z %:::z" 0 19800)"#,
                "+05:30 +05:30:00 +05:30",
            ),
            (
                r#"(format-time-string "%:::z %:::z" 0 -5415)"#,
                "-01:30:15 -01:30:15",
            ),
            (r#"(format-time-string "%:::z" 0 3600)"#, "+01"),
        ] {
            assert_eq!(text(src, &env, &ctx), expected, "{src}");
        }
        for zone in [
            "\"EST5EDT,M3.2.0,M11.1.0\"",
            "\"Europe/Rome\"",
            "'nowhere",
            "1e9",
            "1.5",
        ] {
            let src = format!("(format-time-string \"%z\" 0 {zone})");
            assert!(eval_str(&src, &env, &ctx).is_err(), "{src}");
        }
    }

    #[test]
    fn local_time_is_utc_moved_by_the_offset_it_names() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        for at in [-2208988800i64, 0, 1234567890, 1751328000, 1766448000] {
            // +hh:mm:ss, as a zone of the past may be seconds off a minute.
            let offset = text(&format!("(format-time-string \"%::z\" {at})"), &env, &ctx);
            let sign = if offset.starts_with('-') { -1 } else { 1 };
            let part = |at: usize| -> i64 { offset[at..at + 2].parse().expect("digits") };
            let seconds = sign * (part(1) * 3600 + part(4) * 60 + part(7));
            assert_eq!(
                text(&format!("(format-time-string \"%F %T\" {at})"), &env, &ctx),
                text(
                    &format!("(format-time-string \"%F %T\" {at} {seconds})"),
                    &env,
                    &ctx
                ),
                "at {at}, local time {offset}"
            );
            assert_eq!(
                text(
                    &format!("(format-time-string \"%F %T %z %Z\" {at})"),
                    &env,
                    &ctx
                ),
                text(
                    &format!("(format-time-string \"%F %T %z %Z\" {at} 'wall)"),
                    &env,
                    &ctx
                ),
            );
        }
    }

    #[test]
    fn a_time_is_read_in_each_form_emacs_takes() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        for (src, expected) in [
            ("(float-time '(1 2))", "65538"),
            ("(float-time '(0 1 500000))", "1.5"),
            ("(float-time '(0 1 0 500000))", "1.0000005"),
            ("(float-time '(3 . 2))", "1.5"),
            ("(float-time '(-3 . 2))", "-1.5"),
            ("(float-time 2.5)", "2.5"),
            ("(float-time -1)", "-1"),
        ] {
            assert_eq!(answer(src, &env, &ctx), expected, "{src}");
        }
        for src in [
            "(float-time \"now\")",
            "(float-time '(1 2 3 4 5))",
            "(float-time '(1))",
            "(float-time '(1 . 0))",
            "(float-time '(1.5 . 2))",
            "(float-time '(a b))",
            "(float-time (/ 1.0 0))",
            "(float-time 1e300)",
            "(format-time-string \"%Y\" 'tomorrow)",
            "(float-time 1 2)",
            "(current-time 1)",
        ] {
            assert!(eval_str(src, &env, &ctx).is_err(), "{src}");
        }
    }

    #[test]
    fn current_time_and_float_time_tell_the_time_now() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let before = now();
        let parts = eval_str("(current-time)", &env, &ctx).expect("current-time");
        let floated = number("(float-time)", &env, &ctx);
        let after = now();
        let (items, _) = parts.split_list();
        assert_eq!(items.len(), 4, "{parts:?}");
        let n = |at: usize| match &items[at] {
            LispExp::Number(n) => *n,
            other => panic!("{other:?}"),
        };
        let seconds = n(0) * 65536.0 + n(1) + n(2) / 1e6 + n(3) / 1e12;
        assert!(n(1) < 65536.0 && n(2) < 1e6 && n(3) < 1e12 && n(3) % 1000.0 == 0.0);
        assert!(
            before - 1e-6 <= seconds && seconds <= after + 1e-6,
            "{seconds}"
        );
        assert!(
            before - 1e-6 <= floated && floated <= after + 1e-6,
            "{floated}"
        );
        let stamp = number("(string-to-number (format-time-string \"%s\"))", &env, &ctx);
        assert!((stamp - after).abs() < 2.0, "{stamp}");
        // The list goes back into the functions that read a time.
        let back = number("(float-time (current-time))", &env, &ctx);
        assert!(back >= floated - 1e-6, "{back}");
    }
}
