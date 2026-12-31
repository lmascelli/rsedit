//! What differs between two texts: the blocks of lines, words or characters
//! that stand one in place of the other, the fewest units changed that a
//! bounded search finds, each block put where a reader expects it.
//!
//! Design: `doc/architettura-editor.typ, <confronto>`.
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

/// What a comparison takes as one thing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    /// A line with the newline that ends it. A last line with no newline
    /// differs from the same line with one, and nothing after a last newline
    /// is no line.
    #[default]
    Line,
    /// A run of letters, digits and underscores, a run of blanks, or any
    /// other character by itself, a newline among them.
    Word,
    /// A character.
    Char,
}

/// Which blanks make a difference. A blank is a character of white space; the
/// newline is one only at the end of a line taken as a unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blanks {
    /// All of them.
    #[default]
    Count,
    /// All but those at the end of a line.
    Trailing,
    /// Whether there are some, but not how many; at the end of a line, none.
    Amount,
    /// None of them.
    Ignored,
}

/// How two texts are compared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// What is taken as one thing.
    pub unit: Unit,
    /// Which blanks make a difference.
    pub blanks: Blanks,
    /// Whether upper and lower case are the same.
    pub fold_case: bool,
}

/// The part of one text a block takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// Where it begins, in characters.
    pub from: usize,
    /// Where it ends, in characters: `from` when the other text has a unit
    /// here that this one has not.
    pub to: usize,
    /// How many units come before it.
    pub first: usize,
    /// How many units it takes.
    pub count: usize,
}

/// A part of the old text and the part of the new one that takes its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    /// What the old text has.
    pub old: Part,
    /// What the new text has instead.
    pub new: Part,
}

/// How many edits a search goes through, at least, before it is cut short. A
/// box of the search with more is divided where the search got furthest,
/// which may not be on a shortest path: it bounds the time two texts with
/// nothing in common take, and is far past what a day's edits come to.
const LEAST_EDITS: usize = 512;

/// How many steps of the search go by between two calls of the function that
/// is told of them.
const STEPS_TOLD: usize = 4096;

/// How many of the places a block can move to are looked at: where there are
/// more, as in a run of equal lines, none reads better than another.
const MOST_SLIDE: usize = 100;

/// How many blank lines are looked past to find the line above or below.
const MOST_BLANK: usize = 20;

/// Returns the blocks by which NEW differs from OLD, in order: none when they
/// are the same. Between two blocks there is always at least one unit the two
/// have in common, and replacing in OLD each block's part with the other's
/// gives NEW, but for what OPTIONS says makes no difference.
///
/// TELL is called with the steps taken since its last call, as the search
/// goes: an error it returns stops the search, and is returned.
///
/// # Errors
///
/// The error TELL returned.
pub fn compare<E>(
    old: &str,
    new: &str,
    options: Options,
    tell: &mut dyn FnMut(usize) -> Result<(), E>,
) -> Result<Vec<Block>, E> {
    let mut names = Names::default();
    let old = Units::of(old, options, &mut names);
    let new = Units::of(new, options, &mut names);
    let (old_changed, new_changed) = changed(&old.names, &new.names, names.known(), tell)?;
    let pairs = settled(pairs(&old_changed, &new_changed), &old, &new);
    Ok(pairs
        .into_iter()
        .map(|pair| Block {
            old: old.part(pair.old),
            new: new.part(pair.new),
        })
        .collect())
}

/// The number that stands for each different unit: two units are the same
/// when their numbers are.
#[derive(Default)]
struct Names<'a> {
    numbers: HashMap<Cow<'a, str>, u32>,
}

impl<'a> Names<'a> {
    fn number(&mut self, unit: Cow<'a, str>) -> u32 {
        let next = u32::try_from(self.numbers.len()).unwrap_or(u32::MAX);
        *self.numbers.entry(unit).or_insert(next)
    }

    /// Returns how many numbers have been given: all are below it.
    fn known(&self) -> usize {
        self.numbers.len()
    }
}

/// A text cut in units.
struct Units<'a> {
    /// The number of each.
    names: Vec<u32>,
    /// Where each begins and ends, in characters.
    spans: Vec<(usize, usize)>,
    /// The lines, when they are the units.
    lines: Vec<&'a str>,
    /// How many characters the text has.
    chars: usize,
}

impl<'a> Units<'a> {
    fn of(text: &'a str, options: Options, names: &mut Names<'a>) -> Self {
        let mut units = Self {
            names: Vec::new(),
            spans: Vec::new(),
            lines: Vec::new(),
            chars: 0,
        };
        match options.unit {
            Unit::Line => units.cut_lines(text, options, names),
            Unit::Word | Unit::Char => units.cut_tokens(text, options, names),
        }
        units
    }

    fn cut_lines(&mut self, text: &'a str, options: Options, names: &mut Names<'a>) {
        for line in text.split_inclusive('\n') {
            let end = self.chars + line.chars().count();
            self.names
                .push(names.number(folded(line_name(line, options.blanks), options.fold_case)));
            self.spans.push((self.chars, end));
            self.lines.push(line);
            self.chars = end;
        }
    }

    fn cut_tokens(&mut self, text: &'a str, options: Options, names: &mut Names<'a>) {
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let class = Class::of(first);
            let whole = match class {
                Class::Blank => true,
                Class::Word => options.unit == Unit::Word,
                Class::Other => false,
            };
            let bytes = if whole {
                rest.find(|c| Class::of(c) != class).unwrap_or(rest.len())
            } else {
                first.len_utf8()
            };
            let (token, after) = rest.split_at(bytes);
            rest = after;
            let start = self.chars;
            self.chars += token.chars().count();
            if class != Class::Blank {
                let name = names.number(folded(Cow::Borrowed(token), options.fold_case));
                self.names.push(name);
                self.spans.push((start, self.chars));
                continue;
            }
            let ends_line = after.is_empty() || after.starts_with('\n');
            match options.blanks {
                Blanks::Ignored => {}
                Blanks::Trailing | Blanks::Amount if ends_line => {}
                Blanks::Amount => {
                    self.names.push(names.number(Cow::Borrowed(" ")));
                    self.spans.push((start, self.chars));
                }
                Blanks::Trailing | Blanks::Count if options.unit == Unit::Word => {
                    self.names.push(names.number(Cow::Borrowed(token)));
                    self.spans.push((start, self.chars));
                }
                Blanks::Trailing | Blanks::Count => {
                    for (nth, (at, c)) in token.char_indices().enumerate() {
                        let blank = &token[at..at + c.len_utf8()];
                        self.names.push(names.number(Cow::Borrowed(blank)));
                        self.spans.push((start + nth, start + nth + 1));
                    }
                }
            }
        }
    }

    /// Returns the part of the text the units of RANGE take.
    fn part(&self, range: Range<usize>) -> Part {
        let from = self
            .spans
            .get(range.start)
            .map_or(self.chars, |&(from, _)| from);
        let to = if range.is_empty() {
            from
        } else {
            self.spans[range.end - 1].1
        };
        Part {
            from,
            to,
            first: range.start,
            count: range.len(),
        }
    }
}

/// What a character is to a comparison by words.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Word,
    Blank,
    Other,
}

impl Class {
    fn of(c: char) -> Self {
        if c.is_alphanumeric() || c == '_' {
            Class::Word
        } else if c.is_whitespace() && c != '\n' {
            Class::Blank
        } else {
            Class::Other
        }
    }
}

/// Returns what LINE is compared by when BLANKS says which blanks count.
fn line_name(line: &str, blanks: Blanks) -> Cow<'_, str> {
    match blanks {
        Blanks::Count => Cow::Borrowed(line),
        Blanks::Trailing => Cow::Borrowed(line.trim_end()),
        Blanks::Amount => {
            let mut name = String::with_capacity(line.len());
            let mut after_blank = false;
            for c in line.trim_end().chars() {
                if !c.is_whitespace() {
                    name.push(c);
                } else if !after_blank {
                    name.push(' ');
                }
                after_blank = c.is_whitespace();
            }
            Cow::Owned(name)
        }
        Blanks::Ignored => Cow::Owned(line.chars().filter(|c| !c.is_whitespace()).collect()),
    }
}

/// Returns NAME in lower case when FOLD says so.
fn folded(name: Cow<'_, str>, fold: bool) -> Cow<'_, str> {
    if fold {
        Cow::Owned(name.to_lowercase())
    } else {
        name
    }
}

/// Returns, for OLD and for NEW, which of their units are not in what the two
/// have in common, in order. KNOWN is more than any of their numbers.
fn changed<E>(
    old: &[u32],
    new: &[u32],
    known: usize,
    tell: &mut dyn FnMut(usize) -> Result<(), E>,
) -> Result<(Vec<bool>, Vec<bool>), E> {
    let mut old_changed = vec![false; old.len()];
    let mut new_changed = vec![false; new.len()];
    // A unit the other text has not is in no common subsequence: without
    // those the search has less to go through, and finds the same.
    let kept_old = kept(old, new, known, &mut old_changed);
    let kept_new = kept(new, old, known, &mut new_changed);
    tell(old.len() + new.len())?;
    let old: Vec<u32> = kept_old.iter().map(|&at| old[at]).collect();
    let new: Vec<u32> = kept_new.iter().map(|&at| new[at]).collect();
    let mut search = Search::new(&old, &new, tell);
    let mut boxes = vec![(0..old.len(), 0..new.len())];
    while let Some((mut xs, mut ys)) = boxes.pop() {
        while !xs.is_empty() && !ys.is_empty() && old[xs.start] == new[ys.start] {
            xs.start += 1;
            ys.start += 1;
        }
        while !xs.is_empty() && !ys.is_empty() && old[xs.end - 1] == new[ys.end - 1] {
            xs.end -= 1;
            ys.end -= 1;
        }
        if xs.is_empty() || ys.is_empty() {
            xs.for_each(|x| old_changed[kept_old[x]] = true);
            ys.for_each(|y| new_changed[kept_new[y]] = true);
            continue;
        }
        let (x, y) = search.middle(&xs, &ys)?;
        boxes.push((x..xs.end, y..ys.end));
        boxes.push((xs.start..x, ys.start..y));
    }
    search.told()?;
    Ok((old_changed, new_changed))
}

/// Returns where in UNITS are those OTHER has too, and marks the others in
/// CHANGED.
fn kept(units: &[u32], other: &[u32], known: usize, changed: &mut [bool]) -> Vec<usize> {
    let mut there = vec![false; known];
    for &unit in other {
        there[unit as usize] = true;
    }
    units
        .iter()
        .enumerate()
        .filter(|&(at, &unit)| {
            changed[at] = !there[unit as usize];
            !changed[at]
        })
        .map(|(at, _)| at)
        .collect()
}

/// The search for a point in the middle of a shortest path between two
/// sequences, Myers' algorithm in linear space: a path goes right through a
/// unit only OLD has, down through one only NEW has, and down a diagonal
/// through those both have. Two searches go to meet each other, from the
/// start and from the end, an edit at a time, each keeping for every diagonal
/// `x - y` the furthest point it reaches.
struct Search<'a, E> {
    old: &'a [u32],
    new: &'a [u32],
    /// The furthest x from the start on each diagonal, and [`DEAD`] where
    /// there is none.
    ahead: Vec<isize>,
    /// The furthest x from the end on each diagonal, and [`DEAD_BACK`] where
    /// there is none.
    back: Vec<isize>,
    /// The index of diagonal 0 in the two.
    zero: isize,
    /// How many edits either search goes through before the box is cut where
    /// one got furthest.
    most: usize,
    /// The steps `tell` has not been told of yet.
    steps: usize,
    tell: &'a mut dyn FnMut(usize) -> Result<(), E>,
}

/// Where no path of the search from the start is.
const DEAD: isize = isize::MIN / 2;
/// Where no path of the search from the end is.
const DEAD_BACK: isize = isize::MAX / 2;

impl<'a, E> Search<'a, E> {
    fn new(
        old: &'a [u32],
        new: &'a [u32],
        tell: &'a mut dyn FnMut(usize) -> Result<(), E>,
    ) -> Self {
        // From -new.len() to old.len().
        let diagonals = old.len() + new.len() + 1;
        Self {
            old,
            new,
            ahead: vec![DEAD; diagonals],
            back: vec![DEAD_BACK; diagonals],
            zero: new.len() as isize,
            most: (diagonals.isqrt()).max(LEAST_EDITS),
            steps: 0,
            tell,
        }
    }

    /// Tells of the steps not told of yet.
    fn told(&mut self) -> Result<(), E> {
        (self.tell)(std::mem::take(&mut self.steps))
    }

    fn step(&mut self, steps: usize) -> Result<(), E> {
        self.steps += steps;
        if self.steps < STEPS_TOLD {
            return Ok(());
        }
        self.told()
    }

    /// Returns a point where a shortest path from the first corner of the box
    /// to its last can be cut in two, or a point far along a path when the
    /// shortest has more edits than are looked for. The box has units of
    /// both, and the two differ at its first and at its last: the point is
    /// neither corner.
    fn middle(&mut self, xs: &Range<usize>, ys: &Range<usize>) -> Result<(usize, usize), E> {
        let (x0, x1) = (xs.start as isize, xs.end as isize);
        let (y0, y1) = (ys.start as isize, ys.end as isize);
        let (old, new, zero) = (self.old, self.new, self.zero);
        let at = |diagonal: isize| (zero + diagonal) as usize;
        // The diagonals of the box, and those of its two corners.
        let (least, last) = (x0 - y1, x1 - y0);
        let (first, end) = (x0 - y0, x1 - y1);
        let odd = (end - first) & 1 != 0;
        // The diagonals EDITS away from ONE that are in the box and are
        // reached with that many edits: every other one.
        let reach = |one: isize, edits: isize| {
            let below = (least - (one - edits)).max(0);
            let above = (one + edits - last).max(0);
            (
                one - edits + below + (below & 1),
                one + edits - above - (above & 1),
            )
        };
        self.ahead[at(first)] = x0;
        self.back[at(end)] = x1;
        for edits in 1.. {
            let (was_low, was_high) = reach(first, edits - 1);
            let (low, high) = reach(first, edits);
            let mut walked = 0;
            for diagonal in (low..=high).step_by(2) {
                let mut x = DEAD;
                if diagonal > was_low {
                    let right = self.ahead[at(diagonal - 1)] + 1;
                    if right <= x1 {
                        x = right;
                    }
                }
                if diagonal < was_high {
                    let down = self.ahead[at(diagonal + 1)];
                    if down - diagonal <= y1 {
                        x = x.max(down);
                    }
                }
                if x >= x0 {
                    let from = x;
                    while x < x1
                        && x - diagonal < y1
                        && old[x as usize] == new[(x - diagonal) as usize]
                    {
                        x += 1;
                    }
                    walked += (x - from) as usize;
                } else {
                    x = DEAD;
                }
                self.ahead[at(diagonal)] = x;
                if odd && x != DEAD {
                    let (low, high) = reach(end, edits - 1);
                    if (low..=high).contains(&diagonal) && x >= self.back[at(diagonal)] {
                        return Ok((x as usize, (x - diagonal) as usize));
                    }
                }
            }
            let (was_low, was_high) = reach(end, edits - 1);
            let (back_low, back_high) = reach(end, edits);
            for diagonal in (back_low..=back_high).step_by(2) {
                let mut x = DEAD_BACK;
                if diagonal < was_high {
                    let left = self.back[at(diagonal + 1)] - 1;
                    if left >= x0 {
                        x = left;
                    }
                }
                if diagonal > was_low {
                    let up = self.back[at(diagonal - 1)];
                    if up != DEAD_BACK && up - diagonal >= y0 {
                        x = x.min(up);
                    }
                }
                if x <= x1 {
                    let from = x;
                    while x > x0
                        && x - diagonal > y0
                        && old[x as usize - 1] == new[(x - diagonal) as usize - 1]
                    {
                        x -= 1;
                    }
                    walked += (from - x) as usize;
                } else {
                    x = DEAD_BACK;
                }
                self.back[at(diagonal)] = x;
                if !odd && x != DEAD_BACK && (low..=high).contains(&diagonal) {
                    let ahead = self.ahead[at(diagonal)];
                    if ahead != DEAD && ahead >= x {
                        return Ok((x as usize, (x - diagonal) as usize));
                    }
                }
            }
            self.step(walked + (high - low + back_high - back_low) as usize / 2 + 2)?;
            if edits as usize >= self.most {
                return Ok(self.furthest((x0, y0, low, high), (x1, y1, back_low, back_high)));
            }
        }
        unreachable!("the two searches meet before they have been everywhere")
    }

    /// Returns the point furthest from its corner, the first or the last,
    /// that the searches have reached: with as many edits, it is the one with
    /// most units in common behind it.
    fn furthest(
        &self,
        (x0, y0, low, high): (isize, isize, isize, isize),
        (x1, y1, back_low, back_high): (isize, isize, isize, isize),
    ) -> (usize, usize) {
        let at = |diagonal: isize| (self.zero + diagonal) as usize;
        let ahead = (low..=high)
            .step_by(2)
            .map(|diagonal| (self.ahead[at(diagonal)], diagonal))
            .filter(|&(x, _)| x != DEAD)
            .map(|(x, diagonal)| (x + (x - diagonal) - x0 - y0, x, x - diagonal))
            .max();
        let back = (back_low..=back_high)
            .step_by(2)
            .map(|diagonal| (self.back[at(diagonal)], diagonal))
            .filter(|&(x, _)| x != DEAD_BACK)
            .map(|(x, diagonal)| (x1 + y1 - x - (x - diagonal), x, x - diagonal))
            .max();
        let (_, x, y) = ahead
            .max(back)
            .expect("a search reaches at least one point");
        (x as usize, y as usize)
    }
}

/// A block, as the units each text has in it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pair {
    old: Range<usize>,
    new: Range<usize>,
}

impl Pair {
    /// Returns the pair moved BY units on, or back when it is negative.
    fn moved(&self, by: isize) -> Self {
        let moved = |range: &Range<usize>| {
            range.start.saturating_add_signed(by)..range.end.saturating_add_signed(by)
        };
        Self {
            old: moved(&self.old),
            new: moved(&self.new),
        }
    }

    /// Returns the pair that goes from the start of this one to the end of
    /// NEXT.
    fn with(&self, next: &Self) -> Self {
        Self {
            old: self.old.start..next.old.end,
            new: self.new.start..next.new.end,
        }
    }
}

/// Returns the blocks the marks of the two texts make: the units neither
/// marks go in pairs, in order.
fn pairs(old_changed: &[bool], new_changed: &[bool]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    let (mut x, mut y) = (0, 0);
    let run = |changed: &[bool], from: usize| {
        changed[from..]
            .iter()
            .take_while(|&&changed| changed)
            .count()
    };
    while x < old_changed.len() || y < new_changed.len() {
        let (removed, added) = (run(old_changed, x), run(new_changed, y));
        if removed + added == 0 {
            (x, y) = (x + 1, y + 1);
            continue;
        }
        pairs.push(Pair {
            old: x..x + removed,
            new: y..y + added,
        });
        (x, y) = (x + removed, y + added);
    }
    pairs
}

/// Returns PAIRS with each block that only adds, or only removes, where it
/// reads best. Such a block can move over a unit equal to the one at its
/// other end, and the change is the same: `+b +a` after an `a` says what
/// `+a +b` before it does. Moved up against another block, the two are one.
fn settled(pairs: Vec<Pair>, old: &Units<'_>, new: &Units<'_>) -> Vec<Pair> {
    let mut settled: Vec<Pair> = Vec::with_capacity(pairs.len());
    let mut coming = pairs.into_iter().peekable();
    while let Some(mut pair) = coming.next() {
        loop {
            let (units, range) = match (pair.old.is_empty(), pair.new.is_empty()) {
                (true, false) => (new, pair.new.clone()),
                (false, true) => (old, pair.old.clone()),
                _ => break,
            };
            let names = &units.names;
            let above = pair.old.start - settled.last().map_or(0, |before| before.old.end);
            let up = (1..=above)
                .take_while(|by| names[range.start - by] == names[range.end - by])
                .count();
            if up == above
                && let Some(before) = settled.pop()
            {
                pair = before.with(&pair.moved(-(up as isize)));
                continue;
            }
            let after = coming.peek().map(|next| next.old.start);
            let below = after.unwrap_or(old.names.len()) - pair.old.end;
            let down = (0..below)
                .take_while(|by| names[range.start + by] == names[range.end + by])
                .count();
            if down == below
                && let Some(next) = coming.next()
            {
                pair = pair.moved(down as isize).with(&next);
                continue;
            }
            pair = pair.moved(best_move(units, &range, up, down));
            break;
        }
        settled.push(pair);
    }
    settled
}

/// Returns how far the block RANGE of UNITS is best moved, from UP units back
/// to DOWN units on: for lines, where it begins and ends as a paragraph or a
/// definition would, and among equal places, and for anything else, the last.
fn best_move(units: &Units<'_>, range: &Range<usize>, up: usize, down: usize) -> isize {
    let down = down as isize;
    if units.lines.is_empty() {
        return down;
    }
    (-(up as isize)..=down)
        .rev()
        .take(MOST_SLIDE)
        .min_by_key(|&by| {
            let begins = range.start.saturating_add_signed(by);
            let ends = range.end.saturating_add_signed(by);
            roughness(&units.lines, begins) + roughness(&units.lines, ends)
        })
        .unwrap_or(down)
}

/// Returns how badly LINES break before line AT, 0 being the best: a break is
/// good before a line indented as little as those around it and after a blank
/// one, and bad between what opens a block and its body, or between the body
/// and what closes it.
fn roughness(lines: &[&str], at: usize) -> usize {
    if at >= lines.len() {
        return 0;
    }
    if at == 0 {
        // No better than between two lines alike, or a line added to a run of
        // equal ones would be the first of the file.
        return 1;
    }
    let below = lines[at..]
        .iter()
        .take(MOST_BLANK)
        .find_map(|line| indentation(line));
    let above = lines[..at]
        .iter()
        .rev()
        .take(MOST_BLANK)
        .find_map(|line| indentation(line));
    let mut roughness = 4 * below.unwrap_or(0);
    if indentation(lines[at]).is_none() {
        roughness += 2;
    } else if lines[at].trim_start().starts_with([')', ']', '}']) {
        roughness += 4;
    }
    if indentation(lines[at - 1]).is_some() {
        roughness += if above == below { 1 } else { 3 };
    }
    roughness
}

/// Returns how many columns LINE is indented by, tabs going to the next
/// multiple of eight, or `None` when it is blank.
fn indentation(line: &str) -> Option<usize> {
    let mut columns: usize = 0;
    for c in line.chars() {
        match c {
            '\t' => columns = (columns + 1).next_multiple_of(8),
            c if c.is_whitespace() => columns += 1,
            _ => return Some(columns),
        }
    }
    None
}
