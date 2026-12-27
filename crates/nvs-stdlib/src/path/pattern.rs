//! `Core\Path::matches`' pattern syntax, `rule:core-classes/path-matches-is-one-pattern-syntax`:
//! one parse, and a match that never backtracks.
//!
//! A pattern is split into parts at either separator, the way [`super::parse`] splits a path, and
//! each part that is not `**` compiles to a small program over graphemes. A path is matched by a
//! simulation of every live position at once, on two levels: the parts of the pattern against
//! the parts of the path, and inside one part, the program against the graphemes of one name.
//! Each pair of (pattern part, path part) is run at most once, and one run visits each
//! instruction at most twice per grapheme. So the work is bounded by the pattern's length times
//! the path's length, whatever the pattern is. [`Pattern::matches_counting`] returns that count,
//! for the test that bounds it. That product may still be seconds of work, so [`Pattern::matches`]
//! reads the request's deadline as it goes.
//!
//! `walk`'s `skip` parses each of its patterns once with [`Pattern::parse`] and matches many paths
//! against it. **What it spends:** the parsed parts while the pattern is in use, and two mark
//! vectors of one entry per instruction for the length of one match. The path's graphemes are
//! read as the match goes and never collected. A one-code-point literal is kept inline, so no
//! character of the pattern costs an allocation of its own. Before it parses, [`Pattern::parse`]
//! asks the request's memory ceiling for [`BYTES_PER_PATTERN_BYTE`] per byte of the pattern, so a
//! pattern too long for the request stops it before anything is built.

use std::fmt;

use nvs_runtime::DeadlineBatch;
use unicode_segmentation::UnicodeSegmentation;

/// The most one byte of a pattern costs while it is parsed and matched, which [`Pattern::parse`]
/// asks the request's memory ceiling for before it starts. A byte is at most one grapheme, and
/// one grapheme is at most one instruction, so this is the parser's grapheme, an instruction
/// twice over for the list's growth, and a run's mark and three list entries.
const BYTES_PER_PATTERN_BYTE: usize =
    size_of::<&str>() + 2 * size_of::<Inst>() + size_of::<u32>() + 3 * size_of::<usize>();

/// One parsed pattern.
#[derive(Debug)]
pub struct Pattern {
    /// The parts, in order, with empty ones dropped.
    parts: Vec<Part>,
    /// Whether the parts are compared from the first part of the path. When this is `false`, the
    /// one part is compared with the path's last part, its name.
    anchored: bool,
}

/// One part of a pattern, between two separators.
#[derive(Debug)]
enum Part {
    /// `**`: zero or more parts of the path.
    Any,
    /// Anything else: one part of the path, matched by its program.
    Name(Program),
}

/// One part's program. The last instruction is [`Inst::Match`].
#[derive(Debug)]
struct Program {
    /// The instructions, entered at `0`.
    insts: Vec<Inst>,
}

/// One instruction of a part's program.
#[derive(Debug)]
enum Inst {
    /// One grapheme of the class, then the next instruction.
    One(Class),
    /// `*`: any number of graphemes here, then the next instruction.
    Star,
    /// The start of each alternative of a `{…}`.
    Fork(Box<[usize]>),
    /// The end of one alternative.
    Jump(usize),
    /// The whole name is matched when the run ends here.
    Match,
}

/// What one grapheme is compared with.
#[derive(Debug)]
enum Class {
    /// Exactly this grapheme.
    Literal(Glyph),
    /// `?`: any grapheme.
    Any,
    /// `[…]` or `[!…]`.
    Set { negated: bool, items: Box<[Item]> },
}

/// One grapheme of the pattern. Most graphemes are one code point, and those are kept inline, so a
/// long literal pattern costs no allocation per character.
#[derive(Debug)]
enum Glyph {
    /// A grapheme of one code point.
    Char(char),
    /// A grapheme of more than one code point.
    Cluster(Box<str>),
}

impl Glyph {
    fn of(grapheme: &str) -> Self {
        single(grapheme).map_or_else(|| Self::Cluster(grapheme.into()), Self::Char)
    }

    fn is(&self, grapheme: &str) -> bool {
        match self {
            Self::Char(c) => single(grapheme) == Some(*c),
            Self::Cluster(text) => **text == *grapheme,
        }
    }
}

/// One item of a `[…]`.
#[derive(Debug)]
enum Item {
    /// Exactly this grapheme.
    One(Glyph),
    /// A grapheme of one code point, from the first to the last, both included.
    Range(char, char),
}

/// A pattern that does not parse: the message, which names the position.
#[derive(Debug)]
pub struct PatternError {
    /// The message, without the member's name.
    message: String,
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PatternError {}

/// Either separator, as one grapheme.
fn is_separator(grapheme: &str) -> bool {
    grapheme == "/" || grapheme == "\\"
}

/// A grapheme of exactly one code point, or `None`.
fn single(grapheme: &str) -> Option<char> {
    let mut chars = grapheme.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

impl Class {
    /// Whether `grapheme` is in this class.
    fn admits(&self, grapheme: &str) -> bool {
        match self {
            Self::Literal(glyph) => glyph.is(grapheme),
            Self::Any => true,
            Self::Set { negated, items } => {
                let hit = items.iter().any(|item| match item {
                    Item::One(glyph) => glyph.is(grapheme),
                    Item::Range(low, high) => {
                        single(grapheme).is_some_and(|c| (*low..=*high).contains(&c))
                    }
                });
                hit != *negated
            }
        }
    }
}

/// The parser's place in one pattern.
struct Parser<'a> {
    /// The whole pattern, for the message.
    pattern: &'a str,
    /// Its graphemes.
    graphemes: Vec<&'a str>,
    /// The next grapheme to read.
    at: usize,
}

impl<'a> Parser<'a> {
    /// A [`PatternError`] at the grapheme `index`, counted from 0.
    fn error_at(&self, index: usize, reason: &str) -> PatternError {
        PatternError {
            message: format!(
                "the pattern `{}` is not valid. At character {}, {reason}",
                self.pattern,
                index + 1
            ),
        }
    }

    /// The grapheme at `index`, or `None` past the end.
    fn get(&self, index: usize) -> Option<&'a str> {
        self.graphemes.get(index).copied()
    }

    /// One part, from the current grapheme up to the next separator or the end.
    fn part(&mut self) -> Result<Part, PatternError> {
        let start = self.at;
        if self.get(start) == Some("*") && self.get(start + 1) == Some("*") {
            let after = self.get(start + 2);
            if after.is_none_or(is_separator) {
                self.at = start + 2;
                return Ok(Part::Any);
            }
            return Err(self.error_at(
                start,
                "`**` must be a whole part of the pattern, between two separators.",
            ));
        }
        let mut insts = Vec::new();
        while let Some(grapheme) = self.get(self.at) {
            if is_separator(grapheme) {
                break;
            }
            match grapheme {
                "{" => self.braces(&mut insts)?,
                _ => self.token(&mut insts, false)?,
            }
        }
        insts.push(Inst::Match);
        Ok(Part::Name(Program { insts }))
    }

    /// One `*`, `?`, `[…]` or literal grapheme at the current place, emitted into `insts`.
    fn token(&mut self, insts: &mut Vec<Inst>, in_braces: bool) -> Result<(), PatternError> {
        let here = self.at;
        let grapheme = self.graphemes[here];
        match grapheme {
            "*" => {
                if self.get(here + 1) == Some("*") {
                    return Err(self.error_at(
                        here,
                        if in_braces {
                            "`**` is inside braces. It must be a whole part of the pattern."
                        } else {
                            "`**` must be a whole part of the pattern, between two separators."
                        },
                    ));
                }
                insts.push(Inst::Star);
                self.at += 1;
            }
            "?" => {
                insts.push(Inst::One(Class::Any));
                self.at += 1;
            }
            "[" => {
                let class = self.set()?;
                insts.push(Inst::One(class));
            }
            _ => {
                insts.push(Inst::One(Class::Literal(Glyph::of(grapheme))));
                self.at += 1;
            }
        }
        Ok(())
    }

    /// A `[…]` starting at the current place, which is its `[`.
    fn set(&mut self) -> Result<Class, PatternError> {
        let open = self.at;
        self.at += 1;
        let negated = self.get(self.at) == Some("!");
        if negated {
            self.at += 1;
        }
        let mut items = Vec::new();
        loop {
            let Some(grapheme) = self.get(self.at) else {
                return Err(self.error_at(open, "`[` has no closing `]`."));
            };
            if grapheme == "]" {
                if items.is_empty() {
                    return Err(self.error_at(open, "the set in brackets is empty."));
                }
                self.at += 1;
                return Ok(Class::Set {
                    negated,
                    items: items.into_boxed_slice(),
                });
            }
            if is_separator(grapheme) {
                return Err(self.error_at(
                    self.at,
                    "a separator is inside brackets. A part of a path never contains one.",
                ));
            }
            let is_range = self.get(self.at + 1) == Some("-")
                && self.get(self.at + 2).is_some_and(|end| end != "]");
            if !is_range {
                items.push(Item::One(Glyph::of(grapheme)));
                self.at += 1;
                continue;
            }
            let last = self.graphemes[self.at + 2];
            let (Some(low), Some(high)) = (single(grapheme), single(last)) else {
                return Err(self.error_at(
                    self.at,
                    "a range must start and end with a single code point.",
                ));
            };
            if low > high {
                return Err(self.error_at(
                    self.at,
                    "the range ends before it starts. Write the smaller character first.",
                ));
            }
            items.push(Item::Range(low, high));
            self.at += 3;
        }
    }

    /// A `{…}` starting at the current place, which is its `{`, emitted into `insts`.
    fn braces(&mut self, insts: &mut Vec<Inst>) -> Result<(), PatternError> {
        let open = self.at;
        self.at += 1;
        let fork = insts.len();
        insts.push(Inst::Fork(Box::default()));
        let mut starts = vec![insts.len()];
        let mut jumps = Vec::new();
        loop {
            let Some(grapheme) = self.get(self.at) else {
                return Err(self.error_at(open, "`{` has no closing `}`."));
            };
            match grapheme {
                "}" | "," => {
                    jumps.push(insts.len());
                    insts.push(Inst::Jump(0));
                    self.at += 1;
                    if grapheme == "}" {
                        break;
                    }
                    starts.push(insts.len());
                }
                "{" => {
                    return Err(
                        self.error_at(self.at, "`{` is inside other braces. Braces do not nest.")
                    );
                }
                _ if is_separator(grapheme) => {
                    return Err(self.error_at(
                        self.at,
                        "a separator is inside braces. Each word in braces must be inside one part.",
                    ));
                }
                _ => self.token(insts, true)?,
            }
        }
        let end = insts.len();
        for jump in jumps {
            insts[jump] = Inst::Jump(end);
        }
        insts[fork] = Inst::Fork(starts.into_boxed_slice());
        Ok(())
    }
}

/// How much work a match does between two reads of the deadline. One unit is an instruction read,
/// an item of a `[…]` compared, a mark cleared or a part of the pattern looked at, each a few
/// nanoseconds.
const WORK_PER_POLL: usize = 4096;

/// What one match has done so far, and the deadline it reads.
struct Meter<'d> {
    /// One per instruction added or read and one per pair of parts compared.
    steps: usize,
    /// Work left before the next read of the deadline.
    until_poll: usize,
    /// The request's deadline, or `None` for a match that only counts.
    deadline: Option<&'d mut DeadlineBatch>,
    /// Whether a read found the deadline passed.
    stopped: bool,
}

impl<'d> Meter<'d> {
    fn new(deadline: Option<&'d mut DeadlineBatch>) -> Self {
        Self {
            steps: 0,
            until_poll: WORK_PER_POLL,
            deadline,
            stopped: false,
        }
    }

    /// Counts one step, which is one unit of work.
    fn step(&mut self) {
        self.steps += 1;
        self.work(1);
    }

    /// Counts `units` of work, and reads the deadline when [`WORK_PER_POLL`] of them are done.
    fn work(&mut self, units: usize) {
        if units < self.until_poll {
            self.until_poll -= units;
            return;
        }
        self.until_poll = WORK_PER_POLL;
        if let Some(deadline) = self.deadline.as_deref_mut() {
            self.stopped = deadline.poll();
        }
    }
}

/// The marks and lists one run of a [`Program`] uses, kept across the runs of one match.
struct Scratch {
    /// For each instruction, the generation that last added it.
    marks: Vec<u32>,
    /// The generation of the list being built.
    generation: u32,
    /// The live instructions, and the ones the next grapheme reaches.
    current: Vec<usize>,
    next: Vec<usize>,
    /// The epsilon closure's work list.
    stack: Vec<usize>,
}

impl Scratch {
    fn new() -> Self {
        Self {
            marks: Vec::new(),
            generation: 0,
            current: Vec::new(),
            next: Vec::new(),
            stack: Vec::new(),
        }
    }
}

impl Program {
    /// Adds `pc` and every instruction it reaches without reading a grapheme to `list`.
    fn add(
        &self,
        pc: usize,
        list: &mut Vec<usize>,
        marks: &mut [u32],
        generation: u32,
        stack: &mut Vec<usize>,
        meter: &mut Meter<'_>,
    ) {
        stack.push(pc);
        while let Some(pc) = stack.pop() {
            if marks[pc] == generation {
                continue;
            }
            marks[pc] = generation;
            meter.step();
            match &self.insts[pc] {
                Inst::Fork(targets) => stack.extend(targets.iter().rev()),
                Inst::Jump(target) => stack.push(*target),
                Inst::Star => {
                    list.push(pc);
                    stack.push(pc + 1);
                }
                Inst::One(_) | Inst::Match => list.push(pc),
            }
        }
    }

    /// Whether the whole of `graphemes` is matched. The answer means nothing once `meter` has
    /// stopped.
    fn run<'g>(
        &self,
        graphemes: impl Iterator<Item = &'g str>,
        scratch: &mut Scratch,
        meter: &mut Meter<'_>,
    ) -> bool {
        let Scratch {
            marks,
            generation,
            current,
            next,
            stack,
        } = scratch;
        meter.work(self.insts.len());
        marks.clear();
        marks.resize(self.insts.len(), 0);
        *generation = 1;
        current.clear();
        self.add(0, current, marks, *generation, stack, meter);
        for grapheme in graphemes {
            if current.is_empty() || meter.stopped {
                return false;
            }
            *generation += 1;
            next.clear();
            for &pc in current.iter() {
                meter.step();
                if let Inst::One(Class::Set { items, .. }) = &self.insts[pc] {
                    meter.work(items.len());
                }
                match &self.insts[pc] {
                    Inst::One(class) if class.admits(grapheme) => {
                        self.add(pc + 1, next, marks, *generation, stack, meter);
                    }
                    Inst::Star => self.add(pc, next, marks, *generation, stack, meter),
                    _ => {}
                }
            }
            std::mem::swap(current, next);
        }
        current
            .iter()
            .any(|&pc| matches!(self.insts[pc], Inst::Match))
    }
}

impl Pattern {
    /// Parses `pattern`.
    ///
    /// # Errors
    ///
    /// A [`PatternError`] naming the position for a pattern that is empty, has only separators,
    /// has `**` beside other text, an unclosed or empty `[…]`, a reversed range, an unclosed or
    /// nested `{…}`, or a separator inside brackets or braces.
    pub fn parse(pattern: &str) -> Result<Self, PatternError> {
        if !nvs_runtime::budget::affords(pattern.len().saturating_mul(BYTES_PER_PATTERN_BYTE)) {
            // no case can reach this: the request's memory breach is already recorded, so the
            // `FATAL` that ends it names the ceiling and not this text.
            return Err(PatternError {
                message: "the pattern is too long for the memory limit.".to_owned(),
            });
        }
        let mut parser = Parser {
            pattern,
            graphemes: pattern.graphemes(true).collect(),
            at: 0,
        };
        let Some(first) = parser.get(0) else {
            return Err(PatternError {
                message: "the pattern is empty.".to_owned(),
            });
        };
        let leading = is_separator(first);
        let mut parts = Vec::new();
        loop {
            while parser.get(parser.at).is_some_and(is_separator) {
                parser.at += 1;
            }
            if parser.at == parser.graphemes.len() {
                break;
            }
            parts.push(parser.part()?);
        }
        if parts.is_empty() {
            return Err(PatternError {
                message: format!("the pattern `{pattern}` is not valid. It has only separators."),
            });
        }
        let anchored = leading || parts.len() > 1 || matches!(parts[0], Part::Any);
        Ok(Self { parts, anchored })
    }

    /// Whether `path` matches. It reads `deadline` once per [`WORK_PER_POLL`] of work, and gives
    /// `false` where the deadline passed. So the caller ends with [`DeadlineBatch::finish`] and
    /// uses the answer only after it.
    pub fn matches(&self, path: &str, deadline: &mut DeadlineBatch) -> bool {
        self.simulate(path, &mut Meter::new(Some(deadline)))
    }

    /// Whether `path` matches, and the steps the match took: one per instruction added or read
    /// and one per pair of parts compared.
    pub fn matches_counting(&self, path: &str) -> (bool, usize) {
        let mut meter = Meter::new(None);
        let matched = self.simulate(path, &mut meter);
        (matched, meter.steps)
    }

    /// The match behind [`Self::matches`] and [`Self::matches_counting`]. It is `false` once
    /// `meter` has stopped.
    fn simulate(&self, path: &str, meter: &mut Meter<'_>) -> bool {
        let components = super::parse(path).components;
        let mut scratch = Scratch::new();
        if !self.anchored {
            let (Some(Part::Name(program)), Some(name)) = (self.parts.first(), components.last())
            else {
                return false;
            };
            return program.run(name.graphemes(true), &mut scratch, meter) && !meter.stopped;
        }
        let count = self.parts.len();
        let mut active = vec![false; count + 1];
        active[0] = true;
        self.close(&mut active);
        let mut next = vec![false; count + 1];
        for component in &components {
            meter.work(count);
            next.fill(false);
            for (index, part) in self.parts.iter().enumerate() {
                if !active[index] {
                    continue;
                }
                meter.step();
                match part {
                    Part::Any => next[index] = true,
                    Part::Name(program) => {
                        if program.run(component.graphemes(true), &mut scratch, meter) {
                            next[index + 1] = true;
                        }
                    }
                }
                if meter.stopped {
                    return false;
                }
            }
            self.close(&mut next);
            std::mem::swap(&mut active, &mut next);
            if !active.contains(&true) {
                return false;
            }
        }
        active[count] && !meter.stopped
    }

    /// Adds to `active` every place reached by skipping a `**`, which matches zero parts.
    fn close(&self, active: &mut [bool]) {
        for (index, part) in self.parts.iter().enumerate() {
            if active[index] && matches!(part, Part::Any) {
                active[index + 1] = true;
            }
        }
    }
}
