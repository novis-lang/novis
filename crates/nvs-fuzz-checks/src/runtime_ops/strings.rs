//! Random runs of string operations against a vector of bytes.
//!
//! A [`World`] has a few variables. Each is an [`NvsStr`] and the bytes it must
//! have, and a step changes one or two of them. After each step every variable
//! is compared, so a write that reaches a copy sharing the allocation is seen
//! at once. So is a reference count that is not the number of variables that
//! share the allocation.
//!
//! **The cached count is read without filling it.** After each step a grapheme
//! count the header has must equal a fresh scan. A step also says whether the
//! result still has a count, so a count that is lost fails too.
//!
//! **A variable is a `string` or a `bytes`.** The two share an allocation. A
//! `string` is cut only between code points and takes only whole ones, which is
//! the obligation `rule:types/string-is-utf8` puts on every caller.
//!
//! The joins that read a [`StrPart`] exist only as raw entries. So
//! [`placeholder`] checks the packing of a part and the writer both paths share.

use std::hash::Hash as _;

use nvs_runtime::budget::allocations;
use nvs_runtime::graphemes;
use nvs_runtime::placeholder::{IntBase, IntPlaceholder};
use nvs_runtime::{Ctx, IMMORTAL_REFCOUNT, NvsStr, OwnedValue, PAYLOAD_OFFSET, Room, Run, StrPart};

use super::Digest;
use crate::programs::Draw;

/// The check: runs the string operations `data` names, compares every variable
/// with its model after each one, and panics on a difference or a leak.
pub fn runtime_strings(data: &[u8]) {
    assert_eq!(
        left_over(data),
        0,
        "this run of string operations left bytes behind"
    );
}

/// The bytes the sequence `data` names left behind.
fn left_over(data: &[u8]) -> isize {
    // The first context makes bytes that are kept after it ends.
    drop(Ctx::buffered());
    super::left_over(data, |draw| {
        run(draw);
    })
}

/// How many variables a sequence has.
const VARIABLES: usize = 4;

/// The most bytes one variable keeps, which is past the largest size class. A
/// step that ends past it empties the variable.
const LARGEST: usize = 512;

/// The bytes between two size classes of the runtime's allocator, and how many
/// classes there are.
const CLASS_STEP: usize = 16;
const CLASSES: usize = 16;

/// More bytes than any variable has room for, and a memory limit below them.
const TOO_MANY: usize = 16 * 1024;
const LIMIT: usize = 4 * 1024;

/// A string and the bytes it must have.
struct Variable {
    string: NvsStr,
    model: Vec<u8>,
    /// Whether it is a `string`. A `bytes` has no grapheme count.
    text: bool,
}

impl Variable {
    fn new(string: NvsStr, model: Vec<u8>, text: bool) -> Self {
        Self {
            string,
            model,
            text,
        }
    }

    fn empty() -> Self {
        Self::new(NvsStr::empty_immortal(), Vec::new(), true)
    }

    /// Gives the string to `change`, which consumes it, and keeps the result.
    fn change(&mut self, change: impl FnOnce(NvsStr) -> NvsStr) {
        let string = std::mem::replace(&mut self.string, NvsStr::empty_immortal());
        self.string = change(string);
    }

    /// The bytes as text, for a `string`.
    fn as_text(&self) -> Option<&str> {
        self.text
            .then(|| std::str::from_utf8(&self.model).expect("a `string` is UTF-8"))
    }

    /// The grapheme count the header has, read without a scan. A `bytes` may
    /// share a counted allocation, and gives that count where it is UTF-8.
    fn known(&self) -> Option<usize> {
        std::str::from_utf8(self.string.as_bytes()).ok()?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the line above checked that the bytes are UTF-8"
        )]
        let value = OwnedValue::str(self.string.clone());
        value.get().known_grapheme_count()
    }

    /// The room for `extra` more bytes, asked while this variable's reference
    /// is the value's.
    fn room(&mut self, extra: usize, front: bool) -> Room {
        let string = std::mem::replace(&mut self.string, NvsStr::empty_immortal());
        let value = OwnedValue::bytes(string);
        let room = if front {
            value.get().room_in_front(extra)
        } else {
            value.get().room_behind(extra)
        };
        self.string = value.get().bytes_handle().expect("a `bytes` has a handle");
        room.expect("a `bytes` has room or needs an allocation")
    }

    /// How many bytes the allocation has room for past the live ones.
    fn spare(&self) -> usize {
        self.string.capacity() - self.string.len()
    }

    /// The first thing that is wrong with this variable, where `handles`
    /// variables share its allocation.
    fn difference(&self, handles: usize) -> Option<String> {
        let (string, model) = (&self.string, &self.model);
        if string.as_bytes() != model.as_slice() {
            return Some(format!("the bytes are {:?}", string.as_bytes()));
        }
        if string.len() != model.len() || string.is_empty() != model.is_empty() {
            return Some(format!("the length is {}", string.len()));
        }
        if string.capacity() < model.len() {
            return Some(format!("the capacity is {}", string.capacity()));
        }
        let owners = string.refcount();
        if owners != IMMORTAL_REFCOUNT && owners != handles {
            return Some(format!("{owners} owners, and {handles} variables share it"));
        }
        if string.is_sole() != (owners == 1) {
            return Some(format!("one owner: {}, with {owners}", string.is_sole()));
        }
        let known = self.known()?;
        let scanned = graphemes::count(std::str::from_utf8(model).ok()?);
        (known != scanned).then(|| format!("the cached count is {known}, not {scanned}"))
    }
}

/// Everything one sequence has alive.
struct World {
    variables: Vec<Variable>,
}

impl World {
    /// The number of a variable.
    fn pick(&self, draw: &mut Draw<'_>) -> usize {
        draw.pick(self.variables.len())
    }

    fn drawn(&mut self, draw: &mut Draw<'_>) -> &mut Variable {
        let at = self.pick(draw);
        &mut self.variables[at]
    }
}

/// A step's name, and the operation it makes.
type Step = (&'static str, fn(&mut World, &mut Draw<'_>));

/// Every operation. One written twice is drawn twice as often: most mistakes in
/// a cached count need the count first.
const OPERATIONS: [Step; 23] = [
    ("append", append),
    ("counted append", append_counted),
    ("counted append", append_counted),
    ("append a variable", append_variable),
    ("count", count),
    ("count", count),
    ("digest", digest),
    ("keep", keep),
    ("keep", keep),
    ("drop at an end", drop_at_an_end),
    ("copy", copy),
    ("copy", copy),
    ("prepend", prepend),
    ("prepend a run", prepend_run),
    ("extend", extend),
    ("extend", extend),
    ("repeat", repeat),
    ("rewrite", rewrite),
    ("replace", replace),
    ("new", new),
    ("write", write),
    ("placeholder", placeholder),
    ("a refused allocation", refused),
];

/// Runs the sequence `draw` names, and gives how often it made each operation
/// of [`OPERATIONS`].
fn run(draw: &mut Draw<'_>) -> [usize; OPERATIONS.len()] {
    let mut world = World {
        variables: (0..VARIABLES).map(|_| Variable::empty()).collect(),
    };
    let mut made = [0; OPERATIONS.len()];
    let mut trace = Vec::new();
    while !draw.is_used_up() && trace.len() < super::STEPS {
        let at = draw.pick(OPERATIONS.len());
        let (name, operation) = OPERATIONS[at];
        made[at] += 1;
        trace.push(name);
        operation(&mut world, draw);
        // Two strings with one first byte are one allocation: a header is in
        // front of every payload, an empty one too.
        let places: Vec<*const u8> = world
            .variables
            .iter()
            .map(|variable| variable.string.as_bytes().as_ptr())
            .collect();
        for (index, variable) in world.variables.iter_mut().enumerate() {
            let handles = places.iter().filter(|at| **at == places[index]).count();
            if let Some(difference) = variable.difference(handles) {
                panic!(
                    "variable {index} is wrong after {trace:?}: {difference}\nthe model: {:?}",
                    variable.model
                );
            }
        }
        for variable in &mut world.variables {
            if variable.model.len() > LARGEST {
                *variable = Variable::empty();
            }
        }
    }
    for variable in &world.variables {
        ask_count(variable);
        ask_digest(variable);
    }
    for byte in 0..128 {
        let shared = NvsStr::ascii_byte(&[byte]).expect("every ASCII byte has a string");
        assert!(
            shared.as_bytes() == [byte]
                && shared.refcount() == IMMORTAL_REFCOUNT
                && shared.grapheme_count() == 1,
            "the shared string of byte {byte} changed in {trace:?}"
        );
    }
    made
}

/// A length, mostly one where the allocation of `variable` is just full, or
/// where the result is at the edge of a size class.
fn length(draw: &mut Draw<'_>, variable: &Variable) -> usize {
    let edge = |draw: &mut Draw<'_>| {
        let class = CLASS_STEP * (1 + draw.pick(CLASSES)) + draw.pick(3);
        class.saturating_sub(PAYLOAD_OFFSET + 1)
    };
    match draw.pick(5) {
        0 => draw.pick(4),
        1 => edge(draw),
        2 | 3 => edge(draw).saturating_sub(variable.model.len()),
        _ => (variable.spare() + draw.pick(3)).saturating_sub(1),
    }
}

/// About `length` bytes to write: whole code points for a `string`, whose ends
/// are ones that join a neighbour into one grapheme.
fn piece(draw: &mut Draw<'_>, length: usize, text: bool) -> Vec<u8> {
    const ENDS: [&str; 16] = [
        "",
        "a",
        "x",
        "\r",
        "\n",
        "e",
        "\u{301}",
        "\u{1F1E9}",
        "\u{1F1EA}",
        "\u{1F469}",
        "\u{200D}",
        "\u{1F4BB}",
        "\u{915}\u{94D}",
        "\u{937}",
        "\u{600}",
        "\u{1100}\u{1161}",
    ];
    if length == 0 {
        return Vec::new();
    }
    let front = [draw.one(&ENDS), draw.one(&ENDS)].concat();
    let back = [draw.one(&ENDS), draw.one(&ENDS)].concat();
    let middle = length.saturating_sub(front.len() + back.len());
    let mut bytes = [front.as_str(), &"x".repeat(middle), &back]
        .concat()
        .into_bytes();
    if !text && !bytes.is_empty() {
        // A `bytes` may begin inside a code point, or have no text at all.
        match draw.pick(3) {
            0 => {}
            1 => drop(bytes.remove(0)),
            _ => bytes[0] = 0xff,
        }
    }
    bytes
}

/// The clusters of `piece`, where the caller of a method counted them. A
/// `bytes` has none.
fn counted(draw: &mut Draw<'_>, piece: &[u8], text: bool) -> Option<usize> {
    (text && draw.pick(4) != 3)
        .then(|| graphemes::count(std::str::from_utf8(piece).expect("a piece of text")))
}

/// Whether byte `seam` of `joined` is between two regional indicators, where
/// the runtime leaves a joined count unknown.
fn between_flags(joined: &[u8], seam: usize) -> bool {
    let flag = |c: Option<char>| c.is_some_and(|c| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c));
    let text = std::str::from_utf8(joined).expect("a joined `string` is UTF-8");
    flag(text[..seam].chars().next_back()) && flag(text[seam..].chars().next())
}

/// Checks that `variable` has a count exactly where both joined parts had one,
/// and the seam merges at most two clusters.
fn joined(variable: &Variable, was: Option<usize>, added: Option<usize>, seam: usize) {
    let expected = was.zip(added).is_some_and(|(was, added)| {
        let text = std::str::from_utf8(&variable.model).expect("a joined `string` is UTF-8");
        !between_flags(&variable.model, seam) && graphemes::count(text) + 1 >= was + added
    });
    assert_eq!(
        variable.known().is_some(),
        expected,
        "a join at byte {seam} of {:?} has a count only from two counts",
        variable.model
    );
}

/// A place to cut `variable`: near an end, near half of its capacity, or
/// anywhere. A `string` is cut between two code points.
fn place(draw: &mut Draw<'_>, variable: &Variable) -> usize {
    let len = variable.model.len();
    let mut at = match draw.pick(4) {
        0 => draw.pick(8),
        1 => len.saturating_sub(draw.pick(8)),
        2 => (variable.string.capacity() / 2 + draw.pick(3)).saturating_sub(1),
        _ => len * draw.pick(256) / 255,
    }
    .min(len);
    if let Some(text) = variable.as_text() {
        while !text.is_char_boundary(at) {
            at -= 1;
        }
    }
    at
}

/// How many clusters a cut to `range` removes, where it splits none.
fn removed(variable: &Variable, range: &std::ops::Range<usize>) -> Option<usize> {
    let text = variable.as_text()?;
    let gone = graphemes::count(&text[..range.start]) + graphemes::count(&text[range.end..]);
    let kept = graphemes::count(&text[range.clone()]);
    (gone + kept == graphemes::count(text)).then_some(gone)
}

/// Checks the bound of `NvsStr::keep`: a cut string has room for at most twice
/// its length.
fn is_cut(variable: &Variable, was: Option<usize>, removed: Option<usize>, before: usize) {
    if variable.model.len() == before {
        assert_eq!(variable.known(), was, "a cut of nothing changes no count");
        return;
    }
    assert!(
        variable.string.capacity() <= 2 * variable.model.len(),
        "a cut to {} bytes keeps room for {}",
        variable.model.len(),
        variable.string.capacity()
    );
    assert_eq!(
        variable.known().is_some(),
        was.is_some() && removed.is_some(),
        "a cut keeps a count it was given the difference for"
    );
}

/// Runs `change` on `variable`, and checks that it uses the room `room`
/// answered: the allocation it has, or a new one of exactly that capacity.
fn in_room(variable: &mut Variable, room: Room, change: impl FnOnce(NvsStr) -> NvsStr) {
    let (capacity, before) = (variable.string.capacity(), allocations());
    variable.change(change);
    match room {
        Room::Fits => {
            assert_eq!(allocations(), before, "a write that fits allocated");
            assert_eq!(variable.string.capacity(), capacity);
        }
        Room::Fresh(fresh) => assert_eq!(variable.string.capacity(), fresh),
    }
}

fn ask_count(variable: &Variable) {
    if let Some(text) = variable.as_text() {
        let scanned = graphemes::count(text);
        assert_eq!(variable.string.grapheme_count(), scanned, "of {text:?}");
        assert_eq!(variable.known(), Some(scanned), "a count is kept");
    }
}

fn ask_digest(variable: &Variable) {
    let of = |string: &NvsStr| {
        let mut digest = Digest(0);
        string.hash(&mut digest);
        digest.0
    };
    assert_eq!(
        of(&variable.string),
        of(&NvsStr::new(&variable.model)),
        "a digest is not the one of {:?}",
        variable.model
    );
}

fn count(world: &mut World, draw: &mut Draw<'_>) {
    ask_count(world.drawn(draw));
}

fn digest(world: &mut World, draw: &mut Draw<'_>) {
    let (one, other) = (world.pick(draw), world.pick(draw));
    let (one, other) = (&world.variables[one], &world.variables[other]);
    ask_digest(one);
    assert_eq!(one.string == other.string, one.model == other.model);
}

fn new(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let text = draw.pick(3) != 2;
    let length = length(draw, target);
    let bytes = piece(draw, length, text);
    let string = match draw.pick(4) {
        0 => NvsStr::new(&bytes),
        1 => {
            let (front, back) = bytes.split_at(draw.pick(bytes.len().min(255) + 1));
            NvsStr::from_pieces(&[front, back])
        }
        2 => NvsStr::ascii_byte(&bytes).unwrap_or_else(NvsStr::empty_immortal),
        _ => match std::str::from_utf8(&bytes) {
            Ok(text) => OwnedValue::text(text)
                .get()
                .str_handle()
                .expect("a `string` has a handle"),
            Err(_) => NvsStr::empty_immortal(),
        },
    };
    let model = if string.refcount() == IMMORTAL_REFCOUNT && string.is_empty() {
        Vec::new()
    } else {
        assert_eq!(
            string.capacity(),
            bytes.len(),
            "a new string has no spare room"
        );
        bytes
    };
    *target = Variable::new(string, model, text);
}

/// Shares the allocation, also between a `string` and a `bytes`.
fn copy(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    let source = &world.variables[from];
    let text = match draw.pick(3) {
        0 | 1 => source.text,
        _ => !source.text && std::str::from_utf8(&source.model).is_ok(),
    };
    world.variables[to] = Variable::new(source.string.clone(), source.model.clone(), text);
}

fn append(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let length = length(draw, target);
    let bytes = piece(draw, length, target.text);
    target.change(|string| string.append(&bytes));
    target.model.extend_from_slice(&bytes);
    assert_eq!(target.known(), None, "an append counts nothing");
}

fn append_counted(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let length = length(draw, target);
    let bytes = piece(draw, length, target.text);
    let (was, added) = (target.known(), counted(draw, &bytes, target.text));
    let seam = target.model.len();
    target.change(|string| string.append_counted(&bytes, added));
    target.model.extend_from_slice(&bytes);
    if added.is_some() {
        joined(target, was, added, seam);
    } else {
        assert_eq!(target.known(), None, "an append with no count has none");
    }
}

/// Appends the bytes of a variable, which may share the target's allocation.
fn append_variable(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    let source = &world.variables[from];
    let (string, model, text) = (source.string.clone(), source.model.clone(), source.text);
    let target = &mut world.variables[to];
    target.change(|held| held.append(string.as_bytes()));
    target.model.extend_from_slice(&model);
    target.text &= text;
}

fn keep(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let (one, other) = (place(draw, target), place(draw, target));
    let range = one.min(other)..one.max(other);
    let (was, removed) = (target.known(), removed(target, &range));
    let before = target.model.len();
    target.change(|string| string.keep(range.clone(), removed));
    target.model = target.model[range].to_vec();
    is_cut(target, was, removed, before);
}

fn drop_at_an_end(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let (at, before) = (place(draw, target), target.model.len());
    let was = target.known();
    let removed = if draw.pick(2) == 0 {
        let removed = removed(target, &(at..before));
        target.change(|string| string.drop_front(at, removed));
        target.model.drain(..at);
        removed
    } else {
        let removed = removed(target, &(0..at));
        target.change(|string| string.drop_back(before - at, removed));
        target.model.truncate(at);
        removed
    };
    is_cut(target, was, removed, before);
}

fn prepend(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let length = length(draw, target);
    let bytes = piece(draw, length, target.text);
    write_run(draw, target, Run::once(&bytes), &bytes, true);
}

fn prepend_run(world: &mut World, draw: &mut Draw<'_>) {
    drawn_run(world, draw, true);
}

fn extend(world: &mut World, draw: &mut Draw<'_>) {
    drawn_run(world, draw, false);
}

/// Writes a piece a few times, and then a part of it.
fn drawn_run(world: &mut World, draw: &mut Draw<'_>, front: bool) {
    let target = world.drawn(draw);
    let (copies, length) = (draw.pick(4), length(draw, target));
    let bytes = piece(draw, length / copies.max(1), target.text);
    let mut tail = draw.pick(bytes.len().min(255) + 1);
    if target.text {
        let text = std::str::from_utf8(&bytes).expect("a piece of text");
        while !text.is_char_boundary(tail) {
            tail -= 1;
        }
    }
    let written = [bytes.repeat(copies), bytes[..tail].to_vec()].concat();
    let run = Run::new(&bytes, copies, tail);
    assert_eq!(run.len(), written.len(), "a run knows its length");
    write_run(draw, target, run, &written, front);
}

/// Writes `run`, whose bytes are `written`, at an end of `target`.
fn write_run(
    draw: &mut Draw<'_>,
    target: &mut Variable,
    run: Run<'_>,
    written: &[u8],
    front: bool,
) {
    let (was, added) = (target.known(), counted(draw, written, target.text));
    if run.is_empty() {
        target.change(|string| match front {
            true => string.prepend_run(run, added),
            false => string.extend(run, added),
        });
        assert_eq!(target.known(), was, "a write of nothing changes no count");
        return;
    }
    let room = target.room(written.len(), front);
    let seam = if front {
        in_room(target, room, |string| string.prepend_run(run, added));
        target.model.splice(..0, written.iter().copied());
        written.len()
    } else {
        let seam = target.model.len();
        in_room(target, room, |string| string.extend(run, added));
        target.model.extend_from_slice(written);
        seam
    };
    if added.is_some() {
        joined(target, was, added, seam);
    } else {
        assert_eq!(target.known(), None, "a write with no count has none");
    }
}

fn repeat(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let times = draw.pick(6);
    let len = target.model.len();
    if times < 2 || len == 0 {
        target.change(|string| string.repeated(times));
    } else {
        let room = target.room(len * (times - 1), false);
        in_room(target, room, |string| string.repeated(times));
        assert_eq!(target.known(), None, "a repeated string has no count");
    }
    target.model = target.model.repeat(times);
}

/// Changes the live bytes of a string with one owner where they are. Each
/// change maps ASCII to ASCII, so a `string` stays UTF-8.
fn rewrite(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let change = draw.pick(3);
    let sole = target.string.refcount() == 1;
    let rewritten = target.string.rewrite(|live| match change {
        0 => {
            let mut kept = 0;
            for at in 0..live.len() {
                if live[at] != b'x' {
                    live[kept] = live[at];
                    kept += 1;
                }
            }
            kept
        }
        1 => {
            live.make_ascii_uppercase();
            live.len()
        }
        _ => 0,
    });
    assert_eq!(rewritten, sole, "only a sole string is rewritten");
    if rewritten {
        match change {
            0 => target.model.retain(|byte| *byte != b'x'),
            1 => target.model.make_ascii_uppercase(),
            _ => target.model.clear(),
        }
        assert_eq!(target.known(), None, "a rewritten string has no count");
    }
}

fn replace(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let length = length(draw, target);
    let bytes = piece(draw, length, target.text);
    let capacity = if target.string.is_sole() && bytes.len() <= target.string.capacity() {
        target.string.capacity()
    } else {
        bytes.len()
    };
    target.change(|string| string.replace_with(&bytes));
    target.model = bytes;
    assert_eq!(target.string.capacity(), capacity);
    assert_eq!(target.known(), None, "a replaced string has no count");
}

/// Writes pieces into a string of a drawn capacity, which they may pass.
fn write(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let text = draw.pick(3) != 2;
    let mut capacity = length(draw, target);
    let pieces: Vec<Vec<u8>> = (0..draw.pick(5))
        .map(|_| {
            let length = length(draw, target);
            piece(draw, length, text)
        })
        .collect();
    let fill = |out: &mut nvs_runtime::StrWriter<'_>| {
        for piece in &pieces {
            match std::str::from_utf8(piece) {
                Ok(text) => out.push_str(text),
                Err(_) => out.push(piece),
            }
        }
    };
    let string = if draw.pick(2) == 0 {
        NvsStr::build(capacity, fill)
    } else {
        NvsStr::try_build(capacity, fill).expect("no memory limit is set")
    };
    let mut model = Vec::new();
    for piece in &pieces {
        model.extend_from_slice(piece);
        if model.len() > capacity {
            capacity = model.len().max(2 * capacity);
        }
    }
    assert_eq!(string.capacity(), capacity, "a writer doubles its room");
    *target = Variable::new(string, model, text);
}

/// Packs a `Core\Str::format` placeholder into a [`StrPart`], unpacks it, and
/// writes a number as it says.
fn placeholder(world: &mut World, draw: &mut Draw<'_>) {
    const VALUES: [i64; 8] = [0, 7, -1, 10, -4096, i64::MIN, i64::MAX, 999_999_999];
    const BASES: [IntBase; 6] = [
        IntBase::Signed,
        IntBase::Unsigned,
        IntBase::LowerHex,
        IntBase::UpperHex,
        IntBase::Octal,
        IntBase::Binary,
    ];
    let target = world.drawn(draw);
    let value = VALUES[draw.pick(VALUES.len())];
    let flags = draw.pick(4);
    let drawn = IntPlaceholder {
        base: BASES[draw.pick(BASES.len())],
        plus: flags & 1 == 1,
        left: flags & 2 == 2,
        pad: [' ', '0', 'é', '\u{1F4BB}'][draw.pick(4)],
        width: draw.pick(80),
        precision: [None, Some(0), Some(3), Some(70)][draw.pick(4)],
    };
    let part = StrPart::format(&drawn, value).expect("a width below 80 packs");
    assert_eq!(part.payload.cast_signed(), value);
    let unpacked = IntPlaceholder::of_kind_word(part.kind).expect("a packed word unpacks");
    assert_eq!(unpacked, drawn);
    let string = NvsStr::build(unpacked.len(value), |out| unpacked.write(value, out));
    let model = formatted(&drawn, value).into_bytes();
    assert_eq!(
        string.capacity(),
        model.len(),
        "a placeholder knows its length"
    );
    *target = Variable::new(string, model, true);
}

/// The text `format!` gives for `value` under `placeholder`.
fn formatted(placeholder: &IntPlaceholder, value: i64) -> String {
    let bits = value.cast_unsigned();
    let mut body = match placeholder.base {
        IntBase::Signed if placeholder.plus => format!("{value:+}"),
        IntBase::Signed => value.to_string(),
        IntBase::Unsigned => bits.to_string(),
        IntBase::LowerHex => format!("{bits:x}"),
        IntBase::UpperHex => format!("{bits:X}"),
        IntBase::Octal => format!("{bits:o}"),
        IntBase::Binary => format!("{bits:b}"),
    };
    body.truncate(placeholder.precision.unwrap_or(usize::MAX));
    let missing = placeholder.width.saturating_sub(body.len());
    let pad: String = std::iter::repeat_n(placeholder.pad, missing).collect();
    if placeholder.left {
        return body + &pad;
    }
    let sign = usize::from(placeholder.pad == '0' && body.starts_with(['-', '+']));
    format!("{}{pad}{}", &body[..sign], &body[sign..])
}

/// Asks for more bytes than a request's memory limit allows. An append gives
/// the string back unchanged, and every other method gives the empty string.
fn refused(world: &mut World, draw: &mut Draw<'_>) {
    let target = world.drawn(draw);
    let bytes = vec![b'x'; TOO_MANY];
    let added = target.text.then_some(TOO_MANY);
    let was = target.known();
    let method = draw.pick(8);
    let mut ctx = Ctx::buffered();
    ctx.set_memory_limit(LIMIT);
    target.change(|string| match method {
        0 => string.append(&bytes),
        1 => string.append_counted(&bytes, added),
        2 => string.prepend(&bytes, added),
        3 => string.extend(Run::once(&bytes), added),
        4 => string.replace_with(&bytes),
        5 => string.repeated(TOO_MANY),
        6 => NvsStr::build(TOO_MANY, |_| panic!("a refused writer ran")),
        _ => {
            let built = NvsStr::try_build(TOO_MANY, |_| panic!("a refused writer ran"));
            assert!(built.is_none(), "a build past the limit was allowed");
            string
        }
    });
    // An empty string repeated is empty, and asks for no memory.
    let asked = method != 5 || !target.model.is_empty();
    assert_eq!(
        ctx.memory_breach().is_some(),
        asked,
        "a refusal is recorded"
    );
    drop(ctx);
    if (2..=6).contains(&method) && asked {
        target.model.clear();
        assert_eq!(target.string.refcount(), IMMORTAL_REFCOUNT);
    } else {
        assert_eq!(target.known(), was, "a refused append changes no count");
    }
}

#[cfg(test)]
mod tests {
    use super::{OPERATIONS, left_over, run};
    use crate::programs::{Draw, input};

    /// How many fixed sequences a test runs, and the bytes of each.
    const SEEDS: u64 = if cfg!(miri) { 4 } else { 256 };
    const BYTES: usize = 1024;

    /// The fixed sequences, and the saved inputs of the target.
    fn sequences() -> Vec<Vec<u8>> {
        let saved = crate::tests::seeds("runtime_strings")
            .into_iter()
            .map(|seed| std::fs::read(seed).expect("a readable seed"));
        (0..SEEDS)
            .map(|seed| input(seed, BYTES))
            .chain(saved)
            .collect()
    }

    #[test]
    fn runtime_ops_strings_match_the_model() {
        let mut made = [0; OPERATIONS.len()];
        for sequence in sequences() {
            for (total, count) in made.iter_mut().zip(run(&mut Draw::new(&sequence))) {
                *total += count;
            }
        }
        for ((name, _), count) in OPERATIONS.iter().zip(made) {
            assert!(count > 0, "no sequence made the operation `{name}`");
        }
    }

    #[test]
    fn runtime_ops_strings_free_everything() {
        for (at, sequence) in sequences().iter().enumerate() {
            assert_eq!(left_over(sequence), 0, "sequence {at} left bytes behind");
        }
    }
}
