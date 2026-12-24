//! The time of day as Emacs Lisp reads it: `current-time`, `float-time`,
//! `format-time-string`, `current-time-string`, `decode-time` and
//! `encode-time`, the exact arithmetic of `time-add`, `time-subtract`,
//! `time-less-p` and `time-equal-p`, and `run-at-time`, with the forms of a
//! time Emacs takes. The local
//! time zone is the system's, asked of the C library on the Unix systems
//! whose `struct tm` carries the offset; elsewhere local time is UTC.
//!
//! User manual: the `writing-commands` page.
//! Design: `doc/architettura-editor.typ, <ora-del-giorno>`.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

const NANOS: i128 = 1_000_000_000;

/// A moment, in nanoseconds from the Unix epoch, negative before it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment(i128);

impl Moment {
    fn now() -> Self {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(after) => Self(after.as_nanos() as i128),
            Err(before) => Self(-(before.duration().as_nanos() as i128)),
        }
    }

    fn seconds(self) -> i128 {
        self.0.div_euclid(NANOS)
    }

    fn nanos(self) -> i128 {
        self.0.rem_euclid(NANOS)
    }
}

/// The error Emacs signals for something that is not a time.
fn invalid_time<B: BufferTrait>(value: &ELispExp<B>) -> EvalError<EditorState<B>> {
    EvalError::Signal {
        symbol: ELispExp::symbol("error".into()),
        data: ELispExp::proper_list(vec![
            ELispExp::string("Invalid time specification".into()),
            value.clone(),
        ]),
    }
}

/// Returns VALUE as an integer, if it is a number without a fraction that
/// an `i128` holds.
fn whole<B: BufferTrait>(value: &ELispExp<B>) -> Option<i128> {
    match value {
        ELispExp::Number(n) if n.fract() == 0.0 && n.abs() < 1e30 => Some(*n as i128),
        _ => None,
    }
}

/// The greatest number of seconds a time may stand from the epoch: well past
/// any date a calendar is asked about, and far from the edges of `i128`.
const SECONDS_LIMIT: i128 = 1 << 50;

/// Reads TIME as Emacs does: nil for now; a number of seconds; a list
/// (HIGH LOW USEC PSEC), whose last two or three may be missing; or a pair
/// (TICKS . HZ).
fn moment<B: BufferTrait>(time: Option<&ELispExp<B>>) -> Result<Moment, EvalError<EditorState<B>>> {
    let Some(time) = time.filter(|time| !time.is_nil()) else {
        return Ok(Moment::now());
    };
    let nanos = match time {
        ELispExp::Number(n) if n.is_finite() && n.abs() < SECONDS_LIMIT as f64 => {
            let seconds = n.floor();
            let fraction = ((n - seconds) * 1e9).round() as i128;
            Some(seconds as i128 * NANOS + fraction)
        }
        ELispExp::Cons(_) => {
            let (items, tail) = time.split_list();
            if tail.is_nil() && (2..=4).contains(&items.len()) {
                let parts: Option<Vec<i128>> = items.iter().map(whole).collect();
                parts.map(|parts| {
                    let part = |at: usize| parts.get(at).copied().unwrap_or(0);
                    (part(0) * 65536 + part(1)) * NANOS + part(2) * 1000 + part(3) / 1000
                })
            } else if let ([ticks], Some(hz)) = (items.as_slice(), whole(&tail)) {
                whole(ticks)
                    .filter(|_| hz > 0)
                    .and_then(|ticks| ticks.checked_mul(NANOS))
                    .map(|nanos| nanos.div_euclid(hz))
            } else {
                None
            }
        }
        _ => None,
    };
    nanos
        .map(Moment)
        .filter(|moment| moment.seconds().abs() <= SECONDS_LIMIT)
        .ok_or_else(|| invalid_time(time))
}

pub const CURRENT_TIME_DOC: &str = "(current-time): Return the current time as Emacs does, a list \
         (HIGH LOW USEC PSEC): the seconds since the Unix epoch are HIGH * 65536 + LOW, and USEC \
         and PSEC the microseconds and picoseconds after them. `float-time' turns it into one \
         number, and `format-time-string' into a date.\n\n\
         Example:\n\
         (let ((start (current-time)))\n\
         \x20 (my-work)\n\
         \x20 (message \"%.3f s\" (- (float-time) (float-time start))))";

primitive!(current_time, args, _env, _ctx, {
    exact_arity(args, 0)?;
    let now = Moment::now();
    let (seconds, nanos) = (now.seconds(), now.nanos());
    let number = |n: i128| ELispExp::number(n as f64);
    Ok(ELispExp::proper_list(vec![
        number(seconds.div_euclid(65536)),
        number(seconds.rem_euclid(65536)),
        number(nanos / 1000),
        number(nanos % 1000 * 1000),
    ]))
});

pub const FLOAT_TIME_DOC: &str = "(float-time &optional TIME): Return TIME, the current time when \
         it is nil, as the seconds since the Unix epoch, with their fraction. TIME is any form \
         Emacs takes: a number of seconds, a list (HIGH LOW USEC PSEC) as `current-time' gives, \
         whose last two may be missing, or a pair (TICKS . HZ).\n\n\
         Example:\n\
         (float-time)               ; 1766448000.123456\n\
         (float-time '(0 60))       ; 60";

primitive!(float_time, args, _env, _ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let moment = moment(args.first())?;
    Ok(ELispExp::number(
        moment.seconds() as f64 + moment.nanos() as f64 / 1e9,
    ))
});

// ----------------------------------------------------------------------------
// Time zones
// ----------------------------------------------------------------------------

/// A time zone at one moment: its distance east of UTC, and its name.
#[derive(Clone, Debug, PartialEq)]
struct Zone {
    offset: i128,
    abbreviation: String,
    /// Whether summer time is in effect, which only the system's zone says.
    daylight: bool,
}

impl Zone {
    fn utc() -> Self {
        Self {
            offset: 0,
            abbreviation: "UTC".into(),
            daylight: false,
        }
    }

    /// A zone OFFSET seconds east of UTC, named as Emacs names one given as
    /// a number: "+01", "+0530", "-013015".
    fn numeric(offset: i128) -> Self {
        let sign = if offset < 0 { '-' } else { '+' };
        let distance = offset.abs();
        let (hours, minutes, seconds) = (distance / 3600, distance / 60 % 60, distance % 60);
        let abbreviation = match (minutes, seconds) {
            (0, 0) => format!("{sign}{hours:02}"),
            (_, 0) => format!("{sign}{hours:02}{minutes:02}"),
            _ => format!("{sign}{hours:02}{minutes:02}{seconds:02}"),
        };
        Self {
            offset,
            abbreviation,
            daylight: false,
        }
    }
}

/// The system's zone at the second SECONDS from the epoch, from the C
/// library, which reads `TZ` or the system's setting.
#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
fn local_zone(seconds: i128) -> Option<Zone> {
    let at = libc::time_t::try_from(seconds).ok()?;
    // SAFETY: `tm` is plain integers and one pointer, all of which may be
    // zero, and `localtime_r` writes it whole before it answers.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to live values of the right types, and
    // `localtime_r` keeps neither. It reads `TZ` from the process's
    // environment, which the editor never writes after it starts: `setenv`
    // keeps its own table (`EditorState::environment`), so no write races
    // with the read.
    if unsafe { libc::localtime_r(&at, &mut tm) }.is_null() {
        return None;
    }
    let abbreviation = if tm.tm_zone.is_null() {
        String::new()
    } else {
        // SAFETY: a non-null `tm_zone` is a C string the library keeps for
        // as long as the zone is loaded, and it is copied here at once.
        unsafe { std::ffi::CStr::from_ptr(tm.tm_zone) }
            .to_string_lossy()
            .into_owned()
    };
    Some(Zone {
        offset: i128::from(tm.tm_gmtoff),
        abbreviation,
        daylight: tm.tm_isdst > 0,
    })
}

/// Elsewhere there is no zone to ask for, and local time is UTC.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
)))]
fn local_zone(_seconds: i128) -> Option<Zone> {
    None
}

/// Reads a POSIX rule for a zone without summer time, NAME and the hours
/// west of UTC, as "EST5", "JST-9" or "<+0530>-5:30". Answers None for
/// anything else, a rule with summer time among them.
fn fixed_rule(rule: &str) -> Option<Zone> {
    let (name, rest) = if let Some(quoted) = rule.strip_prefix('<') {
        let end = quoted.find('>')?;
        (&quoted[..end], &quoted[end + 1..])
    } else {
        let end = rule
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rule.len());
        (&rule[..end], &rule[end..])
    };
    if name.len() < 3 || rest.is_empty() {
        return None;
    }
    let (west, clock) = match rest.as_bytes()[0] {
        b'-' => (false, &rest[1..]),
        b'+' => (true, &rest[1..]),
        _ => (true, rest),
    };
    let mut parts = clock.split(':');
    let mut seconds = 0;
    for scale in [3600, 60, 1] {
        let Some(part) = parts.next() else { break };
        if part.is_empty() || part.len() > 2 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        seconds += part.parse::<i128>().ok()? * scale;
    }
    if parts.next().is_some() || seconds > 24 * 3600 {
        return None;
    }
    Some(Zone {
        offset: if west { -seconds } else { seconds },
        abbreviation: name.to_string(),
        daylight: false,
    })
}

/// Reads ZONE as Emacs does, at the moment SECONDS: nil or `wall` for local
/// time, t for UTC, a number of seconds east of UTC, a list (OFFSET ABBR), or
/// a string with a POSIX rule without summer time.
fn zone<B: BufferTrait>(
    zone: Option<&ELispExp<B>>,
    seconds: i128,
) -> Result<Zone, EvalError<EditorState<B>>> {
    let invalid = |value: &ELispExp<B>| EvalError::Signal {
        symbol: ELispExp::symbol("error".into()),
        data: ELispExp::proper_list(vec![
            ELispExp::string("Invalid time zone specification".into()),
            value.clone(),
        ]),
    };
    let offset = |value: &ELispExp<B>| whole(value).filter(|offset| offset.abs() <= 7 * 24 * 3600);
    let Some(zone) = zone.filter(|zone| !zone.is_nil()) else {
        return Ok(local_zone(seconds).unwrap_or_else(Zone::utc));
    };
    match zone {
        ELispExp::Symbol(name) if name.as_str() == "wall" => {
            Ok(local_zone(seconds).unwrap_or_else(Zone::utc))
        }
        ELispExp::Symbol(name) if name.as_str() == "t" => Ok(Zone::utc()),
        ELispExp::Number(_) => offset(zone).map(Zone::numeric).ok_or_else(|| invalid(zone)),
        ELispExp::String(rule) => match rule.as_str() {
            "UTC" | "UTC0" | "GMT" | "GMT0" => Ok(Zone::utc()),
            rule => fixed_rule(rule).ok_or_else(|| invalid(zone)),
        },
        ELispExp::Cons(_) => {
            let (items, tail) = zone.split_list();
            match (items.as_slice(), tail.is_nil()) {
                ([first], true) => offset(first).map(Zone::numeric),
                ([first, ELispExp::String(name)], true) => offset(first).map(|offset| Zone {
                    offset,
                    abbreviation: name.to_string(),
                    daylight: false,
                }),
                _ => None,
            }
            .ok_or_else(|| invalid(zone))
        }
        _ => Err(invalid(zone)),
    }
}

// ----------------------------------------------------------------------------
// The calendar
// ----------------------------------------------------------------------------

/// A moment on the calendar of a zone.
struct Civil {
    year: i128,
    /// 1 to 12.
    month: i128,
    /// 1 to 31.
    day: i128,
    hour: i128,
    minute: i128,
    second: i128,
    /// 0 for Sunday to 6.
    weekday: i128,
    /// 0 for the first of January.
    yearday: i128,
}

/// Returns the days from 1970-01-01 to YEAR-MONTH-DAY, of the Gregorian
/// calendar carried back.
fn days_from_civil(year: i128, month: i128, day: i128) -> i128 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146097 + of_era_days - 719468
}

/// Returns the calendar of the second SECONDS from the epoch, read in a zone
/// OFFSET seconds east of UTC.
fn civil(seconds: i128, offset: i128) -> Civil {
    let local = seconds + offset;
    let days = local.div_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let of_era = z - era * 146097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36524 - of_era / 146096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * of_year + 2) / 153;
    let day = of_year - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = year_of_era + era * 400 + i128::from(month <= 2);
    let time = local.rem_euclid(86400);
    Civil {
        year,
        month,
        day,
        hour: time / 3600,
        minute: time / 60 % 60,
        second: time % 60,
        weekday: (days + 4).rem_euclid(7),
        yearday: days - days_from_civil(year, 1, 1),
    }
}

/// Returns how many ISO weeks YEAR has: 53 when it begins on a Thursday, or
/// is a leap year that begins on a Wednesday.
fn iso_weeks(year: i128) -> i128 {
    let p = |y: i128| (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400)).rem_euclid(7);
    if p(year) == 4 || p(year - 1) == 3 {
        53
    } else {
        52
    }
}

/// Returns the ISO year and week of DATE: weeks begin on a Monday, and the
/// first is the one with the year's first Thursday.
fn iso_week(date: &Civil) -> (i128, i128) {
    let weekday = (date.weekday + 6) % 7 + 1;
    let week = (date.yearday + 1 - weekday + 10) / 7;
    if week < 1 {
        (date.year - 1, iso_weeks(date.year - 1))
    } else if week > iso_weeks(date.year) {
        (date.year + 1, 1)
    } else {
        (date.year, week)
    }
}

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

// ----------------------------------------------------------------------------
// format-time-string
// ----------------------------------------------------------------------------

/// What `format-time-string` writes a date with: the moment, its calendar
/// in the zone, and the zone.
struct Formatting {
    moment: Moment,
    date: Civil,
    zone: Zone,
}

/// How a conversion was asked to pad: the flag, if any, and the width.
#[derive(Clone, Copy, Default)]
struct Pad {
    flag: Option<char>,
    width: Option<usize>,
}

impl Pad {
    /// Writes the number VALUE, padded to WIDTH with FILL unless the flags
    /// say otherwise.
    fn number(self, out: &mut String, value: i128, width: usize, fill: char) {
        let fill = match self.flag {
            Some('-') => None,
            Some('_') => Some(' '),
            Some('0') => Some('0'),
            _ => Some(fill),
        };
        let digits = value.unsigned_abs().to_string();
        let sign = if value < 0 { "-" } else { "" };
        let width = self.width.unwrap_or(width);
        let short = width.saturating_sub(digits.len() + sign.len());
        match fill {
            None => out.push_str(sign),
            Some('0') => {
                out.push_str(sign);
                out.extend(std::iter::repeat_n('0', short));
            }
            Some(fill) => {
                out.extend(std::iter::repeat_n(fill, short));
                out.push_str(sign);
            }
        }
        out.push_str(&digits);
    }

    /// Writes TEXT, in capitals for `^`, in the other case for `#`, padded on
    /// the left to the width asked for.
    fn text(self, out: &mut String, text: &str, swap_down: bool) {
        let text = match self.flag {
            Some('^') => text.to_uppercase(),
            Some('#') if swap_down => text.to_lowercase(),
            Some('#') => text.to_uppercase(),
            _ => text.to_string(),
        };
        let short = self.width.unwrap_or(0).saturating_sub(text.chars().count());
        let fill = if self.flag == Some('0') { '0' } else { ' ' };
        if self.flag != Some('-') {
            out.extend(std::iter::repeat_n(fill, short));
        }
        out.push_str(&text);
    }
}

/// Writes FORMAT for WHAT to OUT. A conversion it does not know is written as
/// it was, as C's strftime does.
fn write_format<B: BufferTrait>(
    out: &mut String,
    format: &str,
    what: &Formatting,
    ctx: &EditorState<B>,
) -> Result<(), EvalError<EditorState<B>>> {
    let date = &what.date;
    let mut chars = format.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut pad = Pad::default();
        while let Some(&(_, flag)) = chars.peek() {
            if !"-_0^#".contains(flag) {
                break;
            }
            pad.flag = Some(flag);
            chars.next();
        }
        let mut width: Option<usize> = None;
        while let Some(&(_, digit)) = chars.peek() {
            let Some(value) = digit.to_digit(10) else {
                break;
            };
            width = Some(
                width
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(value as usize),
            );
            chars.next();
        }
        pad.width = width;
        // The padding is paid for before it is made.
        ctx.consume_fuel(walk_fuel(width.unwrap_or(0)))?;
        while let Some(&(_, 'E' | 'O')) = chars.peek() {
            chars.next();
        }
        let mut colons = 0;
        while let Some(&(_, ':')) = chars.peek() {
            colons += 1;
            chars.next();
        }
        let Some((at, conversion)) = chars.next() else {
            out.push_str(&format[start..]);
            break;
        };
        let twelve = if date.hour % 12 == 0 {
            12
        } else {
            date.hour % 12
        };
        let noon = if date.hour < 12 { "AM" } else { "PM" };
        match conversion {
            'a' => pad.text(out, &DAYS[date.weekday as usize][..3], false),
            'A' => pad.text(out, DAYS[date.weekday as usize], false),
            'b' | 'h' => pad.text(out, &MONTHS[date.month as usize - 1][..3], false),
            'B' => pad.text(out, MONTHS[date.month as usize - 1], false),
            'c' => write_format(out, "%a %b %e %H:%M:%S %Y", what, ctx)?,
            'C' => pad.number(out, date.year.div_euclid(100), 2, '0'),
            'd' => pad.number(out, date.day, 2, '0'),
            'D' | 'x' => write_format(out, "%m/%d/%y", what, ctx)?,
            'e' => pad.number(out, date.day, 2, ' '),
            'F' => write_format(out, "%Y-%m-%d", what, ctx)?,
            'g' => pad.number(out, iso_week(date).0.rem_euclid(100), 2, '0'),
            'G' => pad.number(out, iso_week(date).0, 4, '0'),
            'H' => pad.number(out, date.hour, 2, '0'),
            'I' => pad.number(out, twelve, 2, '0'),
            'j' => pad.number(out, date.yearday + 1, 3, '0'),
            'k' => pad.number(out, date.hour, 2, ' '),
            'l' => pad.number(out, twelve, 2, ' '),
            'm' => pad.number(out, date.month, 2, '0'),
            'M' => pad.number(out, date.minute, 2, '0'),
            'n' => out.push('\n'),
            'N' => {
                // The digits asked for, nine unless said, the rest cut off.
                let digits = width.unwrap_or(9).clamp(1, 9);
                let value = what.moment.nanos() / 10i128.pow(9 - digits as u32);
                Pad {
                    flag: pad.flag,
                    width: Some(digits),
                }
                .number(out, value, digits, '0');
            }
            'p' => pad.text(out, noon, true),
            'P' => pad.text(out, &noon.to_lowercase(), false),
            'r' => write_format(out, "%I:%M:%S %p", what, ctx)?,
            'R' => write_format(out, "%H:%M", what, ctx)?,
            's' => pad.number(out, what.moment.seconds(), 1, '0'),
            'S' => pad.number(out, date.second, 2, '0'),
            't' => out.push('\t'),
            'T' | 'X' => write_format(out, "%H:%M:%S", what, ctx)?,
            'u' => pad.number(out, (date.weekday + 6) % 7 + 1, 1, '0'),
            'U' => pad.number(out, (date.yearday + 7 - date.weekday) / 7, 2, '0'),
            'V' => pad.number(out, iso_week(date).1, 2, '0'),
            'w' => pad.number(out, date.weekday, 1, '0'),
            'W' => pad.number(out, (date.yearday + 7 - (date.weekday + 6) % 7) / 7, 2, '0'),
            'y' => pad.number(out, date.year.rem_euclid(100), 2, '0'),
            'Y' => pad.number(out, date.year, 4, '0'),
            'z' => {
                let offset = what.zone.offset;
                let sign = if offset < 0 { '-' } else { '+' };
                let distance = offset.abs();
                let (hours, minutes, seconds) =
                    (distance / 3600, distance / 60 % 60, distance % 60);
                let text = match colons {
                    0 => format!("{sign}{hours:02}{minutes:02}"),
                    1 => format!("{sign}{hours:02}:{minutes:02}"),
                    2 => format!("{sign}{hours:02}:{minutes:02}:{seconds:02}"),
                    // As short as it can be and still be exact.
                    _ => match (minutes, seconds) {
                        (0, 0) => format!("{sign}{hours:02}"),
                        (_, 0) => format!("{sign}{hours:02}:{minutes:02}"),
                        _ => format!("{sign}{hours:02}:{minutes:02}:{seconds:02}"),
                    },
                };
                pad.text(out, &text, false);
            }
            'Z' => pad.text(out, &what.zone.abbreviation, true),
            '%' => out.push('%'),
            _ => out.push_str(&format[start..at + conversion.len_utf8()]),
        }
    }
    Ok(())
}

pub const FORMAT_TIME_STRING_DOC: &str = "(format-time-string FORMAT &optional TIME ZONE): Return \
         TIME, the current time when it is nil, written by FORMAT, as Emacs's function and C's \
         strftime write it: %Y the year, %m the month, %d the day, %H, %M and %S the hour, minute \
         and second, %a and %b the names of the day and the month, %F for %Y-%m-%d, %T for \
         %H:%M:%S, %z and %Z the zone, %s the seconds since the epoch, %N the nanoseconds and %% \
         a percent sign; the `writing-commands' page has the rest. A flag after the % pads with spaces (_), \
         zeros (0) or not at all (-), or writes capitals (^), and a width may follow it. ZONE is \
         nil for local time, t for UTC, a number of seconds east of it, a list (OFFSET ABBR), or \
         a POSIX rule without summer time, as \"JST-9\". The names are English.\n\n\
         Example:\n\
         (format-time-string \"%Y-%m-%d %H:%M\")\n\
         (format-time-string \"%F %T %z\" 0 t)   ; \"1970-01-01 00:00:00 +0000\"";

primitive!(format_time_string, args, _env, ctx, {
    if !(1..=3).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let format = args::text(args.first())?;
    let moment = moment(args.get(1))?;
    let zone = zone(args.get(2), moment.seconds())?;
    let what = Formatting {
        moment,
        date: civil(moment.seconds(), zone.offset),
        zone,
    };
    ctx.consume_fuel(walk_fuel(format.len()))?;
    let mut out = String::with_capacity(format.len() * 2);
    write_format(&mut out, &format, &what, ctx)?;
    Ok(ELispExp::string(out))
});

// ----------------------------------------------------------------------------
// Exact times: arithmetic, comparison, decoding and encoding
// ----------------------------------------------------------------------------

/// The form a time was written in, which decides the form of a sum.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Integer,
    Float,
    List,
    TicksHz,
}

/// A time as Emacs holds one, exactly: TICKS / HZ seconds from the epoch.
#[derive(Clone, Copy)]
struct Stamp {
    ticks: i128,
    hz: i128,
    form: Form,
}

const TRILLION: i128 = 1_000_000_000_000;

/// The greatest power of two a float's HZ may be, so that a sum stays inside
/// an `i128`: a float nearer zero than 2^-74 loses its last bits.
const FLOAT_SCALE_LIMIT: i32 = 100;

/// N as Emacs reads a float time: TICKS / HZ exactly, HZ the float's
/// frequency, one over the distance to the next float, or 1 if that is more.
fn float_stamp(n: f64) -> Stamp {
    let bits = n.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = i128::from(bits & ((1 << 52) - 1));
    let (mantissa, scale) = if exponent == 0 {
        (fraction, 1074)
    } else {
        (fraction | (1 << 52), 1075 - exponent)
    };
    let sign = if n.is_sign_negative() { -1 } else { 1 };
    if n == 0.0 || scale <= 0 {
        return Stamp {
            ticks: n as i128,
            hz: 1,
            form: Form::Float,
        };
    }
    let (mantissa, scale) = if scale > FLOAT_SCALE_LIMIT {
        (mantissa >> (scale - FLOAT_SCALE_LIMIT), FLOAT_SCALE_LIMIT)
    } else {
        (mantissa, scale)
    };
    Stamp {
        ticks: sign * mantissa,
        hz: 1 << scale,
        form: Form::Float,
    }
}

/// Reads TIME as Emacs does, exactly: nil for now, in nanoseconds; a
/// number, whole for whole seconds; a list (HIGH LOW USEC PSEC), whose last
/// two may be missing; or a pair (TICKS . HZ).
fn stamp<B: BufferTrait>(time: Option<&ELispExp<B>>) -> Result<Stamp, EvalError<EditorState<B>>> {
    let Some(time) = time.filter(|time| !time.is_nil()) else {
        return Ok(Stamp {
            ticks: Moment::now().0,
            hz: NANOS,
            form: Form::List,
        });
    };
    let stamp = match time {
        ELispExp::Number(n) if n.is_finite() && n.abs() < SECONDS_LIMIT as f64 => {
            Some(if n.fract() == 0.0 {
                Stamp {
                    ticks: *n as i128,
                    hz: 1,
                    form: Form::Integer,
                }
            } else {
                float_stamp(*n)
            })
        }
        ELispExp::Cons(_) => {
            let (items, tail) = time.split_list();
            if tail.is_nil() && (2..=4).contains(&items.len()) {
                let parts: Option<Vec<i128>> = items.iter().map(whole).collect();
                parts.map(|parts| {
                    let seconds = parts[0] * 65536 + parts[1];
                    let (ticks, hz) = match parts[2..] {
                        [] => (seconds, 1),
                        [usec] => (seconds * 1_000_000 + usec, 1_000_000),
                        [usec, psec, ..] => {
                            (seconds * TRILLION + usec * 1_000_000 + psec, TRILLION)
                        }
                    };
                    Stamp {
                        ticks,
                        hz,
                        form: Form::List,
                    }
                })
            } else if let ([ticks], Some(hz)) = (items.as_slice(), whole(&tail)) {
                whole(ticks).filter(|_| hz > 0).map(|ticks| Stamp {
                    ticks,
                    hz,
                    form: Form::TicksHz,
                })
            } else {
                None
            }
        }
        _ => None,
    };
    stamp
        .filter(|stamp| stamp.ticks.div_euclid(stamp.hz).abs() <= SECONDS_LIMIT)
        .ok_or_else(|| invalid_time(time))
}

/// The greatest common divisor of A and B, positive, or 0 for two zeros.
fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// A + B, or A - B, as (TICKS, HZ), by Emacs 29's `time_arith`: the same HZ
/// stays; two others give their least common multiple, reduced by what the
/// sum shares with it, but never below the smaller of the two. None when it
/// does not fit an `i128`.
fn arith(a: Stamp, b: Stamp, subtract: bool) -> Option<(i128, i128)> {
    let b_ticks = if subtract {
        b.ticks.checked_neg()?
    } else {
        b.ticks
    };
    if a.hz == b.hz {
        return Some((a.ticks.checked_add(b_ticks)?, a.hz));
    }
    let least = a.hz.min(b.hz);
    let shared = gcd(a.hz, b.hz);
    let (fa, fb) = (a.hz / shared, b.hz / shared);
    let mut hz = fa.checked_mul(b.hz)?;
    let mut ticks = fb
        .checked_mul(a.ticks)?
        .checked_add(fa.checked_mul(b_ticks)?)?;
    let common = gcd(ticks, hz);
    if common > 1 {
        ticks /= common;
        hz /= common;
        if hz < least {
            let scale = least / gcd(hz, least);
            ticks = ticks.checked_mul(scale)?;
            hz = hz.checked_mul(scale)?;
        }
    }
    Some((ticks, hz))
}

/// TICKS / HZ in the form Emacs 29 answers a sum in: a number for whole
/// seconds; (TICKS . HZ) when either part was written so, or when HZ does
/// not divide a trillion; (HIGH LOW USEC PSEC) otherwise.
fn time_value<B: BufferTrait>(ticks: i128, hz: i128, forms: [Form; 2]) -> ELispExp<B> {
    let number = |n: i128| ELispExp::number(n as f64);
    if hz == 1 {
        number(ticks)
    } else if forms.contains(&Form::TicksHz) || TRILLION % hz != 0 {
        ELispExp::cons(number(ticks), number(hz))
    } else {
        let picos = ticks * (TRILLION / hz);
        let (seconds, rest) = (picos.div_euclid(TRILLION), picos.rem_euclid(TRILLION));
        ELispExp::proper_list(vec![
            number(seconds.div_euclid(65536)),
            number(seconds.rem_euclid(65536)),
            number(rest / 1_000_000),
            number(rest % 1_000_000),
        ])
    }
}

/// The error for a time past what can be computed exactly.
fn time_overflow<B: BufferTrait>() -> EvalError<EditorState<B>> {
    EvalError::Signal {
        symbol: ELispExp::symbol("overflow-error".into()),
        data: ELispExp::proper_list(vec![ELispExp::string("Time overflow".into())]),
    }
}

fn add_or_subtract<B: BufferTrait>(
    args: &[ELispExp<B>],
    subtract: bool,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    exact_arity(args, 2)?;
    let (a, b) = (stamp(args.first())?, stamp(args.get(1))?);
    let (ticks, hz) = arith(a, b, subtract).ok_or_else(time_overflow)?;
    Ok(time_value(ticks, hz, [a.form, b.form]))
}

pub const TIME_ADD_DOC: &str = "(time-add A B): Return the sum of the times A and B, exactly, as \
         Emacs 29 does: a number when it is whole seconds, otherwise (TICKS . HZ) or the list \
         (HIGH LOW USEC PSEC) of `current-time'. A time is any form `float-time' takes, nil for \
         now; a number of seconds counts as a time too.\n\n\
         Example:\n\
         (time-add 1 2)                   ; 3\n\
         (time-add '(0 1 500000) 0.5)     ; (0 2 0 0)";

primitive!(time_add, args, _env, _ctx, { add_or_subtract(args, false) });

pub const TIME_SUBTRACT_DOC: &str = "(time-subtract A B): Return the time A less B, exactly, in \
         the form `time-add' answers in: the difference of two times is a number of seconds, \
         which is a time as well.\n\n\
         Example:\n\
         (time-subtract '(0 5) 7)                   ; -2\n\
         (float-time (time-subtract nil start))     ; seconds since START";

primitive!(time_subtract, args, _env, _ctx, {
    add_or_subtract(args, true)
});

/// Compares A and B exactly; as floats past what an `i128` holds.
fn compare(a: Stamp, b: Stamp) -> std::cmp::Ordering {
    match (a.ticks.checked_mul(b.hz), b.ticks.checked_mul(a.hz)) {
        (Some(left), Some(right)) => left.cmp(&right),
        _ => (a.ticks as f64 / a.hz as f64).total_cmp(&(b.ticks as f64 / b.hz as f64)),
    }
}

/// Whether A and B are the same symbol, which Emacs compares as equal times
/// without reading either.
fn same_symbol<B: BufferTrait>(a: &ELispExp<B>, b: &ELispExp<B>) -> bool {
    matches!((a, b), (ELispExp::Symbol(x), ELispExp::Symbol(y)) if x == y)
}

pub const TIME_LESS_P_DOC: &str = "(time-less-p A B): Return t if the time A is before the time \
         B, nil otherwise, comparing them exactly. nil is now.\n\n\
         Example:\n\
         (time-less-p deadline nil)   ; t once DEADLINE has passed";

primitive!(time_less_p, args, _env, _ctx, {
    exact_arity(args, 2)?;
    if same_symbol(&args[0], &args[1]) && !args[0].is_nil() {
        return Ok(ELispExp::nil());
    }
    let (a, b) = (stamp(args.first())?, stamp(args.get(1))?);
    Ok(ELispExp::boolean(compare(a, b).is_lt()))
});

pub const TIME_EQUAL_P_DOC: &str = "(time-equal-p A B): Return t if the times A and B are the \
         same, exactly, whatever their forms, nil otherwise. nil is now: two nils are equal, \
         and nil and another time are not.\n\n\
         Example:\n\
         (time-equal-p 1 '(0 1))   ; t";

primitive!(time_equal_p, args, _env, _ctx, {
    exact_arity(args, 2)?;
    let (a, b) = (&args[0], &args[1]);
    if a.is_nil() || b.is_nil() {
        return Ok(ELispExp::boolean(a.is_nil() && b.is_nil()));
    }
    if same_symbol(a, b) {
        return Ok(ELispExp::boolean(true));
    }
    Ok(ELispExp::boolean(
        compare(stamp(Some(a))?, stamp(Some(b))?).is_eq(),
    ))
});

/// The whole second of STAMP, rounded down.
fn second_of(stamp: Stamp) -> i128 {
    stamp.ticks.div_euclid(stamp.hz)
}

pub const CURRENT_TIME_STRING_DOC: &str = "(current-time-string &optional TIME ZONE): Return TIME, \
         now when it is nil, as C's ctime writes it, in English, and ZONE as \
         `format-time-string' takes it.\n\n\
         Example:\n\
         (current-time-string 0 t)   ; \"Thu Jan  1 00:00:00 1970\"";

primitive!(current_time_string, args, _env, ctx, {
    if args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let seconds = second_of(stamp(args.first())?);
    let zone = zone(args.get(1), seconds)?;
    let what = Formatting {
        moment: Moment(seconds * NANOS),
        date: civil(seconds, zone.offset),
        zone,
    };
    let mut out = String::with_capacity(24);
    write_format(&mut out, "%a %b %e %H:%M:%S %Y", &what, ctx)?;
    Ok(ELispExp::string(out))
});

pub const DECODE_TIME_DOC: &str = "(decode-time &optional TIME ZONE FORM): Return TIME, now when it \
         is nil, in ZONE as `format-time-string' takes it, as the list (SEC MINUTE HOUR DAY MONTH \
         YEAR DOW DST UTCOFF): DOW 0 for Sunday, DST t in summer time, UTCOFF the seconds east \
         of UTC. SEC is whole, unless FORM is t: then it is (TICKS . HZ) with TIME's HZ, but for \
         whole seconds.\n\n\
         Example:\n\
         (decode-time 0 t)   ; (0 0 0 1 1 1970 4 nil 0)";

primitive!(decode_time, args, _env, _ctx, {
    if args.len() > 3 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 3,
            got: args.len(),
        });
    }
    let stamp = stamp(args.first())?;
    let seconds = second_of(stamp);
    let zone = zone(args.get(1), seconds)?;
    let date = civil(seconds, zone.offset);
    let number = |n: i128| ELispExp::number(n as f64);
    let exact = matches!(args.get(2), Some(ELispExp::Symbol(form)) if form.as_str() == "t");
    let second = if exact && stamp.hz != 1 {
        let minute = seconds - date.second;
        ELispExp::cons(number(stamp.ticks - minute * stamp.hz), number(stamp.hz))
    } else {
        number(date.second)
    };
    Ok(ELispExp::proper_list(vec![
        second,
        number(date.minute),
        number(date.hour),
        number(date.day),
        number(date.month),
        number(date.year),
        number(date.weekday),
        ELispExp::boolean(zone.daylight),
        number(zone.offset),
    ]))
});

/// The offset of local time at the local clock time LOCAL, read as the
/// seconds it would be in UTC: asked again at the moment that gives, as
/// `mktime` settles an hour that summer time moves.
fn local_offset(local: i128) -> i128 {
    let guess = local_zone(local).map_or(0, |zone| zone.offset);
    local_zone(local - guess).map_or(guess, |zone| zone.offset)
}

/// Returns VALUE as a whole number of a decoded time, or the error.
fn field<B: BufferTrait>(value: &ELispExp<B>) -> Result<i128, EvalError<EditorState<B>>> {
    whole(value).ok_or_else(|| EvalError::WrongArgumentType {
        expected: "Integer".into(),
        got: value.clone(),
    })
}

pub const ENCODE_TIME_DOC: &str = "(encode-time TIME &rest OBSOLESCENT-ARGUMENTS): Return the time \
         a decoded TIME names, a list (SEC MINUTE HOUR DAY MONTH YEAR IGNORED DST ZONE) as \
         `decode-time' gives, ZONE as `format-time-string' takes it: (HIGH LOW) for whole \
         seconds, (TICKS . HZ) for a SEC with a fraction. Values out of their range carry \
         over, as the 32nd of a month. The obsolescent form takes SEC MINUTE HOUR DAY MONTH \
         YEAR as arguments, and ZONE last. DST is not read: an hour summer time repeats is \
         taken at its first offset.\n\n\
         Example:\n\
         (encode-time '(40 46 1 9 9 2001 nil nil t))   ; (15258 51712)";

primitive!(encode_time, args, _env, _ctx, {
    let (fields, zone_arg) = match args.len() {
        1 => {
            let (items, _) = args[0].split_list();
            if !matches!(args[0], ELispExp::Cons(_)) || items.len() < 6 {
                return Err(EvalError::WrongArgumentType {
                    expected: "Decoded time".into(),
                    got: args[0].clone(),
                });
            }
            let zone = items.get(8).cloned();
            (items[..6].to_vec(), zone)
        }
        n if n >= 6 => (args[..6].to_vec(), (n > 6).then(|| args[n - 1].clone())),
        n => {
            return Err(EvalError::WrongNumberOfArguments {
                expected: 1,
                got: n,
            });
        }
    };
    let second = match &fields[0] {
        ELispExp::Number(_) => stamp(Some(&fields[0]))?,
        ELispExp::Cons(_) if !fields[0].split_list().1.is_nil() => stamp(Some(&fields[0]))?,
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Number or (TICKS . HZ)".into(),
                got: other.clone(),
            });
        }
    };
    let [minute, hour, day, month, year] = [1, 2, 3, 4, 5].map(|at| field(&fields[at]));
    let (minute, hour, day, month, year) = (minute?, hour?, day?, month?, year?);
    let months = month - 1;
    let (year, month) = (year + months.div_euclid(12), months.rem_euclid(12) + 1);
    let local = (days_from_civil(year, month, 1) + day - 1) * 86400 + hour * 3600 + minute * 60;
    let offset = match zone_arg.as_ref() {
        None => local_offset(local),
        Some(zone_arg) if zone_arg.is_nil() => local_offset(local),
        Some(ELispExp::Symbol(name)) if name.as_str() == "wall" => local_offset(local),
        Some(zone_arg) => zone(Some(zone_arg), local)?.offset,
    };
    let unrepresentable = || EvalError::Signal {
        symbol: ELispExp::symbol("error".into()),
        data: ELispExp::proper_list(vec![ELispExp::string(
            "Specified time is not representable".into(),
        )]),
    };
    let ticks = (local - offset)
        .checked_mul(second.hz)
        .and_then(|base| base.checked_add(second.ticks))
        .filter(|ticks| ticks.div_euclid(second.hz).abs() <= SECONDS_LIMIT)
        .ok_or_else(unrepresentable)?;
    let number = |n: i128| ELispExp::number(n as f64);
    Ok(if second.hz == 1 {
        ELispExp::proper_list(vec![
            number(ticks.div_euclid(65536)),
            number(ticks.rem_euclid(65536)),
        ])
    } else {
        ELispExp::cons(number(ticks), number(second.hz))
    })
});

// ----------------------------------------------------------------------------
// run-at-time
// ----------------------------------------------------------------------------

/// The words `timer-duration` knows, and the seconds of each.
const DURATION_WORDS: [(&str, f64); 14] = [
    ("microsec", 1e-6),
    ("microsecond", 1e-6),
    ("millisec", 0.001),
    ("millisecond", 0.001),
    ("sec", 1.0),
    ("second", 1.0),
    ("min", 60.0),
    ("minute", 60.0),
    ("hour", 3600.0),
    ("day", 86400.0),
    ("week", 604800.0),
    ("fortnight", 1209600.0),
    ("month", 2592000.0),
    ("year", 31557600.0),
];

/// The number at the start of TEXT, digits and a point, as
/// `string-to-number` reads it: 0 when there is none.
fn leading_number(text: &str) -> f64 {
    let mut end = 0;
    let mut point = false;
    for (at, c) in text.char_indices() {
        match c {
            '0'..='9' => end = at + 1,
            '.' if !point => point = true,
            _ => break,
        }
    }
    text[..end].parse().unwrap_or(0.0)
}

/// TEXT as Emacs's `timer-duration` reads it, "2 hours 35 minutes" or
/// "90", in seconds; None for anything else.
fn duration_of(text: &str) -> Option<f64> {
    static PART: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)[ \t]*([0-9.]+)?[ \t]*([a-z]+[a-rt-z])s?[ \t]*")
            .expect("the pattern compiles")
    });
    let mut seconds = Some(0.0);
    let mut start = 0;
    while let Some(part) = PART.captures_at(text, start) {
        let count = part
            .get(1)
            .map_or(1.0, |count| leading_number(count.as_str()));
        let word = &part[2];
        match DURATION_WORDS.iter().find(|(name, _)| *name == word) {
            Some((_, size)) => {
                start = part.get(0).map_or(text.len(), |whole| whole.end());
                seconds = seconds.map(|seconds| seconds + count * size);
            }
            None => {
                seconds = None;
                start = text.len();
            }
        }
    }
    if start == text.len() {
        seconds
    } else if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        Some(leading_number(text))
    } else {
        None
    }
}

/// The time of day at the start of TEXT, as Emacs's `diary-entry-time`
/// reads it, as HOUR * 100 + MINUTE: "1123", "11:23", "11.23", "11pm",
/// "11:23pm". None for anything else.
fn time_of_day(text: &str) -> Option<i128> {
    static CLOCK: std::sync::LazyLock<[regex::Regex; 3]> = std::sync::LazyLock::new(|| {
        [
            r"\A[ \t\n]*([0-9]?[0-9])[:.]?([0-9][0-9])(\b|[^ap])",
            r"\A[ \t\n]*([0-9]?[0-9])([ap])m\b",
            r"\A[ \t\n]*([0-9]?[0-9])[:.]([0-9][0-9])([ap])m\b",
        ]
        .map(|pattern| regex::Regex::new(pattern).expect("the pattern compiles"))
    });
    let number = |text: &str| text.parse::<i128>().ok();
    if let Some(found) = CLOCK[0].captures(text) {
        return Some(number(&found[1])? * 100 + number(&found[2])?);
    }
    if let Some(found) = CLOCK[1].captures(text) {
        let noon = if &found[2] == "p" { 1200 } else { 0 };
        return Some(number(&found[1])? % 12 * 100 + noon);
    }
    let found = CLOCK[2].captures(text)?;
    let noon = if &found[3] == "p" { 1200 } else { 0 };
    Some(number(&found[1])? % 12 * 100 + number(&found[2])? + noon)
}

/// Now, in seconds from the epoch, with their fraction.
fn now_seconds() -> f64 {
    Moment::now().0 as f64 / NANOS as f64
}

pub const RUN_AT_TIME_DOC: &str = "(run-at-time TIME REPEAT FUNCTION &rest ARGS): Call FUNCTION \
         with ARGS at TIME, and then every REPEAT seconds if REPEAT is a number, as \
         `run-with-timer' does, and return its handle. TIME is nil for now; a number of seconds \
         from now; a string of them, as \"90\" or \"2 hours 35 min\"; a time of today, as \
         \"11:23pm\" or \"23:23\", in local time; t, for the next whole multiple of REPEAT \
         since 1970; or any time `float-time' takes. A TIME passed already runs as soon as can \
         be.\n\n\
         Example:\n\
         (run-at-time \"5 min\" nil #'message \"tea\")";

primitive!(run_at_time, args, env, ctx, {
    if args.len() < 3 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 3,
            got: args.len(),
        });
    }
    let invalid_format = || EvalError::Signal {
        symbol: ELispExp::symbol("error".into()),
        data: ELispExp::proper_list(vec![ELispExp::string("Invalid time format".into())]),
    };
    let delay = match &args[0] {
        nil if nil.is_nil() => 0.0,
        ELispExp::Symbol(name) if name.as_str() == "t" => match &args[1] {
            ELispExp::Number(repeat) if *repeat > 0.0 => {
                let now = now_seconds();
                ((now / repeat).floor() + 1.0) * repeat - now
            }
            _ => {
                return Err(EvalError::RuntimeMessage(
                    "Invalid repetition interval".into(),
                ));
            }
        },
        ELispExp::Number(seconds) => *seconds,
        ELispExp::String(text) => match duration_of(text) {
            Some(seconds) => seconds,
            None => {
                let clock = time_of_day(text).ok_or_else(invalid_format)?;
                let now = now_seconds();
                let today = civil(now.floor() as i128, local_offset(now.floor() as i128));
                let local = days_from_civil(today.year, today.month, today.day) * 86400
                    + clock / 100 * 3600
                    + clock % 100 * 60;
                (local - local_offset(local)) as f64 - now
            }
        },
        time => {
            let at = stamp(Some(time))?;
            at.ticks as f64 / at.hz as f64 - now_seconds()
        }
    };
    let mut call = vec![ELispExp::number(delay), args[1].clone()];
    call.extend_from_slice(&args[2..]);
    super::workers::run_with_timer(&call, env, ctx)
});

/// Registers the functions of time and `run-at-time`.
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("current-time", current_time, CURRENT_TIME_DOC);
    into.function("float-time", float_time, FLOAT_TIME_DOC);
    into.function(
        "format-time-string",
        format_time_string,
        FORMAT_TIME_STRING_DOC,
    );
    into.function(
        "current-time-string",
        current_time_string,
        CURRENT_TIME_STRING_DOC,
    );
    into.function("decode-time", decode_time, DECODE_TIME_DOC);
    into.function("encode-time", encode_time, ENCODE_TIME_DOC);
    into.function("time-add", time_add, TIME_ADD_DOC);
    into.function("time-subtract", time_subtract, TIME_SUBTRACT_DOC);
    into.function("time-less-p", time_less_p, TIME_LESS_P_DOC);
    into.function("time-equal-p", time_equal_p, TIME_EQUAL_P_DOC);
    into.function("run-at-time", run_at_time, RUN_AT_TIME_DOC);
}
