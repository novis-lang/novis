//! Random runs of array operations against a list of keys and values.
//!
//! A [`World`] has a few variables. Each is an [`NvsArray`] and the [`Model`]
//! it must equal, and a step changes one or two of them. After each step every
//! variable is compared whole, so a write that reaches a copy sharing the
//! storage is seen at once.
//!
//! The variables share storage with each other, with rows inside each other,
//! with a pool of strings and with a set of constant arrays, which the last
//! comparison reads again.
//!
//! **The model of the append counter** follows `rule:types/arrays`: the next
//! key is one past the largest integer key ever used. A change that makes a
//! list from the entries starts it again at the length.
//!
//! A spread exists only as a raw entry, so [`spread`] makes the writes a spread
//! is defined as.

use std::hash::{Hash as _, Hasher};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use nvs_runtime::array::{AppendThroughFault, Lent, PathKey, UnsetThroughFault, WriteThroughFault};
use nvs_runtime::{ConstantArrays, FieldDefault, NvsArray, NvsStr, OwnedValue, Tag, Value};

use crate::programs::Draw;

/// The check: runs the array operations `data` names, compares every variable
/// with its model after each one, and panics on a difference or a leak.
pub fn runtime_arrays(data: &[u8]) {
    assert_eq!(
        left_over(data),
        0,
        "this run of array operations left bytes behind"
    );
}

/// The bytes the sequence `data` names left behind.
fn left_over(data: &[u8]) -> isize {
    // The process makes these keys once and keeps them.
    LazyLock::force(&ONE_BUCKET);
    super::left_over(data, |draw| {
        run(draw);
    })
}

/// How many variables a sequence has.
const VARIABLES: usize = 4;

/// The most entries, at every depth, one variable keeps. A step that ends past
/// it empties the variable.
const LARGEST: usize = 96;

/// The deepest array stored into another one.
const DEEPEST: usize = 3;

/// A value as the model has it.
#[derive(Clone, Debug)]
enum Held {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    Array(Model),
}

impl Held {
    /// Whether `value` is this value, at every depth.
    fn is(&self, value: Value) -> bool {
        match self {
            Self::Null => value.tag() == Some(Tag::Null),
            Self::Bool(held) => value.as_bool() == Some(*held),
            Self::Int(held) => value.as_int() == Some(*held),
            Self::Float(held) => value.as_float().map(f64::to_bits) == Some(held.to_bits()),
            Self::Text(held) => value.as_text() == Some(held.as_str()),
            Self::Bytes(held) => {
                value.tag() == Some(Tag::Bytes) && value.as_bytes() == Some(held.as_slice())
            }
            Self::Array(held) => value
                .as_array()
                .is_some_and(|array| held.difference(&array).is_none()),
        }
    }

    /// Strict identity (`rule:expressions/equality-semantics`): an `int` and a
    /// `float` are one numeric row, and `NaN` is identical to nothing. Each
    /// `int` a sequence draws has an exact `float`, or no `float` near it.
    fn identical(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a == b,
            (Self::Int(a), Self::Float(b)) | (Self::Float(b), Self::Int(a)) => *a as f64 == *b,
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Bytes(a), Self::Bytes(b)) => a == b,
            (Self::Array(a), Self::Array(b)) => {
                a.entries.len() == b.entries.len()
                    && a.entries
                        .iter()
                        .zip(&b.entries)
                        .all(|((ka, va), (kb, vb))| ka == kb && va.identical(vb))
            }
            _ => false,
        }
    }

    /// Whether a `NaN` is in this value. One array is identical to itself with
    /// no entry read, so an array that has a `NaN` is no needle for the model.
    fn has_nan(&self) -> bool {
        match self {
            Self::Float(held) => held.is_nan(),
            Self::Array(held) => held.entries.iter().any(|(_, value)| value.has_nan()),
            _ => false,
        }
    }
}

/// The integer a key is, where it is one written in decimal.
fn integer(key: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(key).ok()?;
    let number: i64 = text.parse().ok()?;
    (number.to_string() == text).then_some(number)
}

/// One step of a key chain, as the model reads it.
#[derive(Clone, Debug)]
enum At {
    Key(Vec<u8>),
    Append,
}

/// An array as a list of keys and values.
#[derive(Clone, Debug)]
struct Model {
    entries: Vec<(Vec<u8>, Held)>,
    /// The next integer key, or `None` where no integer key was ever used.
    next: Option<i64>,
    /// Whether the storage is a list: every write so far kept the keys `0` to
    /// `n - 1` in order, or the last change made a list again.
    list: bool,
}

impl Model {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
            next: None,
            list: true,
        }
    }

    /// The array that writes of `pairs`, in order, build.
    fn built(pairs: impl IntoIterator<Item = (Vec<u8>, Held)>) -> Self {
        let mut model = Self::new();
        for (key, value) in pairs {
            model.set(key, value);
        }
        model
    }

    /// The entries at every depth.
    fn weight(&self) -> usize {
        self.entries
            .iter()
            .map(|(_, value)| match value {
                Held::Array(row) => 1 + row.weight(),
                _ => 1,
            })
            .sum()
    }

    /// How many arrays are inside each other, this one included.
    fn depth(&self) -> usize {
        let inner = self.entries.iter().map(|(_, value)| match value {
            Held::Array(row) => row.depth(),
            _ => 0,
        });
        1 + inner.max().unwrap_or(0)
    }

    fn position(&self, key: &[u8]) -> Option<usize> {
        self.entries.iter().position(|(held, _)| held == key)
    }

    fn get(&self, key: &[u8]) -> Option<&Held> {
        self.position(key).map(|at| &self.entries[at].1)
    }

    fn get_mut(&mut self, key: &[u8]) -> Option<&mut Held> {
        self.position(key).map(|at| &mut self.entries[at].1)
    }

    fn note(&mut self, number: i64) {
        let after = number.saturating_add(1);
        self.next = Some(self.next.map_or(after, |next| next.max(after)));
    }

    fn set(&mut self, key: Vec<u8>, value: Held) {
        let number = integer(&key);
        if let Some(number) = number {
            self.note(number);
        }
        if let Some(held) = self.get_mut(&key) {
            *held = value;
            return;
        }
        let length = i64::try_from(self.entries.len()).expect("a model is small");
        self.list &= number == Some(length);
        self.entries.push((key, value));
    }

    /// Whether the key the next append writes is taken.
    fn occupied(&self) -> bool {
        self.next == Some(i64::MAX) && self.get(i64::MAX.to_string().as_bytes()).is_some()
    }

    /// Appends, or gives `false` where the next key is taken.
    fn append(&mut self, value: Held) -> bool {
        if self.occupied() {
            return false;
        }
        self.set(self.next.unwrap_or(0).to_string().into_bytes(), value);
        true
    }

    fn remove(&mut self, key: &[u8]) {
        if let Some(at) = self.position(key) {
            self.list &= at + 1 == self.entries.len();
            self.entries.remove(at);
        }
    }

    /// Makes the array the list of its values.
    fn renumber(&mut self) {
        for (at, (key, _)) in self.entries.iter_mut().enumerate() {
            *key = at.to_string().into_bytes();
        }
        let length = i64::try_from(self.entries.len()).expect("a model is small");
        self.next = (length > 0).then_some(length);
        self.list = true;
    }

    /// Keeps the entries `kept` is true for. A list cut `at_the_end` only stays
    /// one, and its next key is its length.
    fn keep(&mut self, kept: impl Fn(usize) -> bool, at_the_end: bool, renumber: bool) {
        let mut at = 0;
        self.entries.retain(|_| {
            at += 1;
            kept(at - 1)
        });
        if renumber || (self.list && at_the_end) {
            self.renumber();
        } else {
            self.list = false;
        }
    }

    /// The nested write of `value` at the end of `path`.
    fn write(&mut self, path: &[At], value: Held) -> Result<(), WriteThroughFault> {
        let (step, rest) = path.split_first().expect("a path has a key");
        if matches!(step, At::Append) && self.occupied() {
            return Err(WriteThroughFault::Occupied);
        }
        if let (At::Key(key), false) = (step, rest.is_empty()) {
            match self.get_mut(key) {
                Some(Held::Array(row)) => return row.write(rest, value),
                None | Some(Held::Null) => {}
                Some(_) => return Err(WriteThroughFault::NotAnArray),
            }
        }
        let stored = if rest.is_empty() {
            value
        } else {
            let mut row = Self::new();
            row.write(rest, value)?;
            Held::Array(row)
        };
        match step {
            At::Key(key) => self.set(key.clone(), stored),
            At::Append => {
                self.append(stored);
            }
        }
        Ok(())
    }

    /// The nested `unset` of the entry at the end of `path`.
    fn unset(&mut self, path: &[At], depth: usize) -> Result<(), UnsetThroughFault> {
        let (step, rest) = path.split_first().expect("a path has a key");
        let key = match step {
            At::Key(key) => key.as_slice(),
            At::Append if rest.is_empty() => return Ok(()),
            At::Append => return Err(UnsetThroughFault::Absent(depth)),
        };
        if rest.is_empty() {
            self.remove(key);
            return Ok(());
        }
        match self.get_mut(key) {
            None => Err(UnsetThroughFault::Absent(depth)),
            Some(Held::Array(row)) => row.unset(rest, depth + 1),
            Some(_) => Err(UnsetThroughFault::NotAnArray),
        }
    }

    /// The nested append of `suffix` to the string at the end of `path`.
    fn extend(
        &mut self,
        path: &[At],
        suffix: &str,
        depth: usize,
    ) -> Result<(), AppendThroughFault> {
        let (step, rest) = path.split_first().expect("a path has a key");
        let held = match step {
            At::Key(key) => self.get_mut(key),
            At::Append => None,
        };
        match (held, rest.is_empty()) {
            (None, _) => Err(AppendThroughFault::Absent(depth)),
            (Some(Held::Text(text)), true) => {
                text.push_str(suffix);
                Ok(())
            }
            (Some(Held::Array(row)), false) => row.extend(rest, suffix, depth + 1),
            (Some(_), _) => Err(AppendThroughFault::NotAString),
        }
    }

    /// The first thing that differs between this model and `array`, read
    /// through every method that names an entry.
    fn difference(&self, array: &NvsArray) -> Option<String> {
        let count = self.entries.len();
        if array.count() != count || array.is_empty() != (count == 0) {
            return Some(format!("the count is {}, not {count}", array.count()));
        }
        if array.next_append_index() != self.next.unwrap_or(0) {
            return Some(format!(
                "the next key is {}, not {:?}",
                array.next_append_index(),
                self.next
            ));
        }
        if array.is_packed_list() != self.list {
            return Some(format!("the storage is a list: {}", !self.list));
        }
        let mut from = 0;
        let mut last = None;
        for (position, (key, value)) in self.entries.iter().enumerate() {
            let name = String::from_utf8_lossy(key);
            let Some(slot) = array.next_slot(from) else {
                return Some(format!("a walk ends before `{name}`"));
            };
            if array.key_at(slot).is_none_or(|held| held.as_bytes() != key)
                || array
                    .slot_key(slot)
                    .is_none_or(|held| held.to_str().as_bytes() != key)
            {
                return Some(format!("the key at position {position} is not `{name}`"));
            }
            if array.slot_of_position(position) != Some(slot) {
                return Some(format!("position {position} is not slot {slot}"));
            }
            if !array.value_at(slot).is_some_and(|held| value.is(held)) {
                return Some(format!("a walk reads another value at `{name}`"));
            }
            if !array.get(key).is_some_and(|held| value.is(held)) {
                return Some(format!("a read of `{name}` gives another value"));
            }
            if let Some(number) = integer(key)
                && !array.get_index(number).is_some_and(|held| value.is(held))
            {
                return Some(format!("a read of the `int` {number} gives another value"));
            }
            last = Some(slot);
            from = slot + 1;
        }
        if array.next_slot(from).is_some() || array.slot_of_position(count).is_some() {
            return Some("a walk goes on past the last entry".to_owned());
        }
        if array.last_slot() != last {
            return Some("the last slot is another one".to_owned());
        }
        None
    }
}

/// An array and the model it must equal.
struct Variable {
    array: NvsArray,
    model: Model,
}

impl Variable {
    fn new() -> Self {
        Self {
            array: NvsArray::new(),
            model: Model::new(),
        }
    }

    /// Appends `number` where the next key is free.
    fn append_int(&mut self, number: i64) {
        if self.model.append(Held::Int(number)) {
            self.array.append(Value::int(number));
        }
    }

    /// A second handle on the same storage.
    fn share(&self) -> Self {
        Self {
            array: self.array.clone(),
            model: self.model.clone(),
        }
    }
}

/// Everything one sequence has alive.
struct World {
    variables: Vec<Variable>,
    /// Strings that elements share, which no nested append may change.
    texts: Vec<(OwnedValue, String)>,
    /// The program's constant arrays, which no write may change.
    constants: Vec<Variable>,
}

/// A step's name, and the operation it makes.
type Step = (&'static str, fn(&mut World, &mut Draw<'_>));

/// Every operation. One written twice is drawn twice as often: a search finds
/// a stale index only between writes.
const OPERATIONS: [Step; 30] = [
    ("append", append),
    ("set a text key", set),
    ("set an int key", set_index),
    ("unset", unset),
    ("nested write", nested_write),
    ("nested write", nested_write),
    ("nested unset", nested_unset),
    ("nested string append", nested_extend),
    ("copy", copy),
    ("fill", fill),
    ("search", search),
    ("search", search),
    ("search", search),
    ("new", new),
    ("constant", constant),
    ("take a row", take_row),
    ("walk a copy", walk_a_copy),
    ("walk in place", walk_in_place),
    ("spread", spread),
    ("window", window),
    ("drop at an end", drop_at_an_end),
    ("prepend", prepend),
    ("replace a window", replace_window),
    ("permute", permute),
    ("keep by mask", keep_by_mask),
    ("rewrite values", rewrite_values),
    ("rekey", rekey),
    ("rename and overwrite", rename_and_overwrite),
    ("lend", lend),
    ("room", room),
];

/// Runs the sequence `draw` names, and gives how often it made each operation
/// of [`OPERATIONS`].
fn run(draw: &mut Draw<'_>) -> [usize; OPERATIONS.len()] {
    let recipes: Arc<[FieldDefault]> = Arc::from(recipes());
    let set = ConstantArrays::on_this_core(&recipes);
    let mut world = World {
        variables: (0..VARIABLES).map(|_| Variable::new()).collect(),
        texts: ["", "short", "a text that is longer than a few words"]
            .into_iter()
            .map(|text| (OwnedValue::text(text), text.to_owned()))
            .collect(),
        constants: recipes
            .iter()
            .enumerate()
            .map(|(slot, recipe)| Variable {
                array: set.get(slot).expect("a slot for each recipe"),
                model: modelled(recipe),
            })
            .collect(),
    };
    let mut made = [0; OPERATIONS.len()];
    let mut trace = Vec::new();
    while !draw.is_used_up() && trace.len() < super::STEPS {
        let at = draw.pick(OPERATIONS.len());
        let (name, operation) = OPERATIONS[at];
        made[at] += 1;
        trace.push(name);
        operation(&mut world, draw);
        for (index, variable) in world.variables.iter_mut().enumerate() {
            if let Some(difference) = variable.model.difference(&variable.array) {
                panic!(
                    "variable {index} is wrong after {trace:?}: {difference}\nthe model: {:?}",
                    variable.model
                );
            }
            if variable.model.weight() > LARGEST {
                *variable = Variable::new();
            }
        }
    }
    for (slot, constant) in world.constants.iter().enumerate() {
        let difference = constant.model.difference(&constant.array);
        assert!(
            difference.is_none(),
            "constant {slot} changed in {trace:?}: {difference:?}"
        );
    }
    for (value, text) in &world.texts {
        assert_eq!(
            value.get().as_text(),
            Some(text.as_str()),
            "a shared string changed in {trace:?}"
        );
    }
    drop(world);
    drop::<Rc<ConstantArrays>>(set);
    drop(recipes);
    assert!(
        ConstantArrays::free_unheld() > 0,
        "the constant arrays outlive their program"
    );
    made
}

/// The constant arrays: a list long enough for an index, and a map with rows.
fn recipes() -> Vec<FieldDefault> {
    let list = |from: i64, count: i64| {
        FieldDefault::Array(
            (0..count)
                .map(|at| (at.to_string(), FieldDefault::Int(from + at)))
                .collect(),
        )
    };
    vec![
        list(0, 10),
        FieldDefault::Array(vec![
            ("a".to_owned(), list(3, 9)),
            ("08".to_owned(), FieldDefault::Str("short".to_owned())),
            ("3".to_owned(), list(0, 2)),
            ("b".to_owned(), FieldDefault::Null),
        ]),
    ]
}

/// The model of a constant array.
fn modelled(recipe: &FieldDefault) -> Model {
    let FieldDefault::Array(entries) = recipe else {
        unreachable!("every recipe is an array")
    };
    Model::built(entries.iter().map(|(key, entry)| {
        let value = match entry {
            FieldDefault::Int(number) => Held::Int(*number),
            FieldDefault::Str(text) => Held::Text(text.clone()),
            FieldDefault::Null => Held::Null,
            _ => Held::Array(modelled(entry)),
        };
        (key.clone().into_bytes(), value)
    }))
}

/// Keeps the one number a key's hash is made of.
struct Digest(u64);

impl Hasher for Digest {
    fn write(&mut self, _: &[u8]) {
        unreachable!("a string hashes as its digest")
    }

    fn write_u64(&mut self, digest: u64) {
        self.0 = digest;
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// Long keys that an index of up to 64 buckets files in one bucket. The digest
/// is keyed once per process, so the keys are searched for, and two processes
/// have different ones. What a sequence does with them is the same in both.
static ONE_BUCKET: LazyLock<Vec<String>> = LazyLock::new(|| {
    (0u32..)
        .map(|n| format!("a long key that shares its bucket with others, number {n}"))
        .filter(|key| {
            let mut digest = Digest(0);
            NvsStr::new(key.as_bytes()).hash(&mut digest);
            digest.finish().is_multiple_of(64)
        })
        .take(8)
        .collect()
});

/// An `int` key: mostly a small one, and at times one at the limits.
fn int_key(draw: &mut Draw<'_>) -> i64 {
    const KEYS: [i64; 20] = [
        0,
        1,
        2,
        3,
        4,
        5,
        6,
        7,
        8,
        9,
        10,
        12,
        40,
        -1,
        -2,
        -7,
        i64::MIN,
        i64::MIN + 1,
        i64::MAX - 1,
        i64::MAX,
    ];
    KEYS[draw.pick(KEYS.len())]
}

/// A `string` key: a number, a text that only looks like one, an empty one, a
/// short one or a long one.
fn text_key(draw: &mut Draw<'_>) -> Vec<u8> {
    const KEYS: [&str; 14] = [
        "a",
        "b",
        "",
        "08",
        "-0",
        "+1",
        "00",
        "1.0",
        " 1",
        "1e1",
        "-",
        "9223372036854775808",
        "-9223372036854775809",
        "é",
    ];
    match draw.pick(3) {
        0 => KEYS[draw.pick(KEYS.len())].as_bytes().to_vec(),
        1 => int_key(draw).to_string().into_bytes(),
        _ => ONE_BUCKET[draw.pick(ONE_BUCKET.len())].as_bytes().to_vec(),
    }
}

/// The key of one of the entries of `model`, or a drawn one.
fn some_key(draw: &mut Draw<'_>, model: &Model) -> Vec<u8> {
    if model.entries.is_empty() || draw.pick(4) == 3 {
        return text_key(draw);
    }
    model.entries[draw.pick(model.entries.len())].0.clone()
}

/// A drawn key chain, in the two forms the two sides take.
struct Path {
    model: Vec<At>,
    keys: Vec<PathStep>,
}

/// One owned step of a [`Path`].
enum PathStep {
    Text(NvsStr),
    Index(i64),
    Append,
}

impl Path {
    /// A chain of one to three keys, which mostly follows the rows `model` has.
    fn drawn(draw: &mut Draw<'_>, model: &Model) -> Self {
        let mut path = Self {
            model: Vec::new(),
            keys: Vec::new(),
        };
        let mut row = Some(model);
        for _ in 0..=draw.pick(3) {
            if draw.pick(5) == 4 {
                path.model.push(At::Append);
                path.keys.push(PathStep::Append);
                row = None;
                continue;
            }
            let key = match row {
                Some(row) => some_key(draw, row),
                None => text_key(draw),
            };
            row = match row.and_then(|row| row.get(&key)) {
                Some(Held::Array(inner)) => Some(inner),
                _ => None,
            };
            path.keys.push(match integer(&key) {
                Some(number) if draw.pick(2) == 0 => PathStep::Index(number),
                _ => PathStep::Text(NvsStr::new(&key)),
            });
            path.model.push(At::Key(key));
        }
        path
    }

    /// The inner keys and the last one, lent for a call.
    fn lent(&self) -> (Vec<PathKey<'_>>, PathKey<'_>) {
        let mut keys: Vec<PathKey<'_>> = self
            .keys
            .iter()
            .map(|step| match step {
                PathStep::Text(key) => PathKey::Str(key),
                PathStep::Index(index) => PathKey::Index(*index),
                PathStep::Append => PathKey::Append,
            })
            .collect();
        let last = keys.pop().expect("a path has a key");
        (keys, last)
    }
}

/// A second reference to what `value`, which is borrowed, refers to.
fn shared(value: Value) -> Value {
    if let Some(array) = value.as_array() {
        return Value::array(NvsArray::clone(&array));
    }
    if let Some(bytes) = value.bytes_handle() {
        return Value::bytes(bytes);
    }
    if let Some(text) = value.str_handle() {
        #[expect(
            clippy::disallowed_methods,
            reason = "the handle is on the payload of a `string`, so its bytes are UTF-8"
        )]
        return Value::str(text);
    }
    value
}

/// Releases a value no array took.
fn release(value: Value) {
    let mut holder = NvsArray::new();
    holder.append(value);
}

impl World {
    /// The number of a variable.
    fn pick(&self, draw: &mut Draw<'_>) -> usize {
        draw.pick(self.variables.len())
    }

    /// A value, with its one reference for the caller, and its model.
    fn value(&self, draw: &mut Draw<'_>) -> (Value, Held) {
        const INTS: [i64; 6] = [0, 1, 2, 3, -1, 1 << 60];
        const FLOATS: [f64; 6] = [0.5, 1.0, -0.0, 2.0, 1_152_921_504_606_846_976.0, f64::NAN];
        match draw.pick(9) {
            0..=2 => {
                let number = INTS[draw.pick(INTS.len())];
                (Value::int(number), Held::Int(number))
            }
            3 => {
                let number = FLOATS[draw.pick(FLOATS.len())];
                (Value::float(number), Held::Float(number))
            }
            4 => {
                let held = draw.pick(2) == 1;
                (Value::bool(held), Held::Bool(held))
            }
            5 => (Value::null(), Held::Null),
            6 => {
                let (value, text) = &self.texts[draw.pick(self.texts.len())];
                (value.clone().into_raw(), Held::Text(text.clone()))
            }
            7 => {
                let bytes = [0xff, u8::try_from(draw.pick(4)).expect("under 4")];
                (
                    Value::bytes(NvsStr::new(&bytes)),
                    Held::Bytes(bytes.to_vec()),
                )
            }
            _ => {
                let row = &self.variables[self.pick(draw)];
                if row.model.depth() > DEEPEST || row.model.weight() > LARGEST / 4 {
                    return (Value::null(), Held::Null);
                }
                (
                    Value::array(row.array.clone()),
                    Held::Array(row.model.clone()),
                )
            }
        }
    }

    /// `count` values.
    fn values(&self, draw: &mut Draw<'_>, count: usize) -> (Vec<Value>, Vec<Held>) {
        (0..count).map(|_| self.value(draw)).unzip()
    }
}

fn new(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    world.variables[at] = Variable {
        array: match draw.pick(3) {
            0 => NvsArray::new(),
            1 => NvsArray::try_new().expect("no memory limit is set"),
            _ => NvsArray::with_capacity(draw.pick(20)),
        },
        model: Model::new(),
    };
}

fn copy(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    world.variables[to] = world.variables[from].share();
}

fn constant(world: &mut World, draw: &mut Draw<'_>) {
    let to = world.pick(draw);
    world.variables[to] = world.constants[draw.pick(world.constants.len())].share();
}

/// Puts a row of one variable into another, so the two share it.
fn take_row(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    let source = &world.variables[from];
    let row = source.model.entries.iter().find_map(|(key, value)| {
        let Held::Array(model) = value else {
            return None;
        };
        let row = source.array.get(key).expect("the model has this key");
        Some(Variable {
            array: NvsArray::clone(&row.as_array().expect("the model has a row here")),
            model: model.clone(),
        })
    });
    if let Some(row) = row {
        world.variables[to] = row;
    }
}

fn append(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let (value, held) = world.value(draw);
    let target = &mut world.variables[at];
    let appended = target.model.append(held);
    match target.array.try_append(value) {
        Ok(()) => assert!(appended, "an append wrote over a taken key"),
        Err(refused) => {
            release(refused);
            assert!(!appended, "an append with a free key was refused");
        }
    }
}

/// Appends enough values that a repeated search builds an index.
fn fill(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    for number in 0..i64::try_from(6 + draw.pick(8)).expect("under 14") {
        world.variables[at].append_int(number);
    }
}

fn set(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let (value, held) = world.value(draw);
    let target = &mut world.variables[at];
    let key = some_key(draw, &target.model);
    let was_there = target.array.replace(NvsStr::new(&key), value);
    assert_eq!(
        was_there,
        target.model.get(&key).is_some(),
        "a write says whether its key was there"
    );
    target.model.set(key, held);
}

fn set_index(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let (value, held) = world.value(draw);
    let key = int_key(draw);
    let target = &mut world.variables[at];
    target.array.set_index(key, value);
    target.model.set(key.to_string().into_bytes(), held);
}

fn unset(world: &mut World, draw: &mut Draw<'_>) {
    let target_at = world.pick(draw);
    let target = &mut world.variables[target_at];
    let key = some_key(draw, &target.model);
    assert_eq!(target.array.has_key(&key), target.model.get(&key).is_some());
    target.array.unset(&key);
    target.model.remove(&key);
    assert!(!target.array.has_key(&key), "a removed key is still there");
}

fn nested_write(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let (value, held) = world.value(draw);
    let target = &mut world.variables[at];
    let path = Path::drawn(draw, &target.model);
    let (inner, last) = path.lent();
    let written = target.array.write_through(&inner, last, value);
    let mut changed = target.model.clone();
    let expected = changed.write(&path.model, held);
    assert_eq!(written, expected, "a nested write at {:?}", path.model);
    if expected.is_ok() {
        target.model = changed;
    }
}

fn nested_unset(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let target = &mut world.variables[at];
    let path = Path::drawn(draw, &target.model);
    let (inner, last) = path.lent();
    let removed = target.array.unset_through(&inner, last);
    let expected = target.model.unset(&path.model, 0);
    assert_eq!(removed, expected, "a nested unset at {:?}", path.model);
}

fn nested_extend(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let (_, suffix) = &world.texts[draw.pick(world.texts.len())];
    let target = &mut world.variables[at];
    let path = Path::drawn(draw, &target.model);
    let (inner, last) = path.lent();
    let appended = target
        .array
        .str_append_through(&inner, last, &NvsStr::new(suffix.as_bytes()));
    let expected = target.model.extend(&path.model, suffix, 0);
    assert_eq!(appended, expected, "a nested append at {:?}", path.model);
}

/// Searches one to three times, because the second search of an unchanged
/// array builds its index.
fn search(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let (value, held) = world.value(draw);
    let needle = {
        let mut holder = NvsArray::new();
        holder.append(value);
        holder
    };
    if matches!(held, Held::Array(_)) && held.has_nan() {
        return;
    }
    let target = &world.variables[at];
    let expected = target
        .model
        .entries
        .iter()
        .position(|(_, value)| value.identical(&held))
        .and_then(|position| target.array.slot_of_position(position));
    let needle = needle.get_index(0).expect("the holder has the needle");
    for _ in 0..=draw.pick(3) {
        assert_eq!(
            target.array.find_value(needle),
            expected,
            "a search for {held:?} in {:?}",
            target.model
        );
    }
}

/// A `foreach` by value: a walk over a copy, while the variable changes.
fn walk_a_copy(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let walked = world.variables[at].share();
    let mut slot = 0;
    for (key, value) in &walked.model.entries {
        let live = walked.array.next_slot(slot).expect("the walk goes on");
        assert!(
            walked
                .array
                .value_at(live)
                .is_some_and(|read| value.is(read)),
            "a change of the variable reached the walk"
        );
        let target = &mut world.variables[at];
        match draw.pick(4) {
            0 => {
                target.array.unset(key);
                target.model.remove(key);
            }
            1 => {
                target.array.set(NvsStr::new(key), Value::int(7));
                target.model.set(key.clone(), Held::Int(7));
            }
            2 => {
                target.append_int(9);
            }
            _ => {}
        }
        slot = live + 1;
    }
    let difference = walked.model.difference(&walked.array);
    assert!(difference.is_none(), "the walked copy: {difference:?}");
}

/// A walk by position whose body writes only the entry it is on. The first
/// write may separate the array, and no entry moves.
fn walk_in_place(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let kept = (draw.pick(2) == 1).then(|| world.variables[at].share());
    let target = &mut world.variables[at];
    let mut slot = 0;
    for (key, value) in &mut target.model.entries {
        let live = target.array.next_slot(slot).expect("the walk goes on");
        assert!(
            target
                .array
                .key_at(live)
                .is_some_and(|read| read.as_bytes() == key.as_slice()),
            "a write of one entry moved the next one"
        );
        if draw.pick(2) == 1 {
            target.array.set(NvsStr::new(key), Value::int(8));
            *value = Held::Int(8);
        }
        slot = live + 1;
    }
    if let Some(kept) = kept {
        let difference = kept.model.difference(&kept.array);
        assert!(difference.is_none(), "the kept copy: {difference:?}");
    }
}

/// The writes `[...$a, ...$b]` is defined as: an integer key is renumbered,
/// and every other key is written under its own name.
fn spread(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    let subject = world.variables[from].share();
    let target = &mut world.variables[to];
    for (key, held) in &subject.model.entries {
        let value = shared(subject.array.get(key).expect("the model has this key"));
        if integer(key).is_none() {
            target.array.set(NvsStr::new(key), value);
            target.model.set(key.clone(), held.clone());
        } else if target.model.append(held.clone()) {
            target.array.append(value);
        } else {
            release(value);
            return;
        }
    }
}

fn window(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let target = &mut world.variables[at];
    let count = target.model.entries.len();
    let (start, end) = (draw.pick(count + 2), draw.pick(count + 2));
    let renumber = draw.pick(2) == 1;
    target.array.keep_window(start, end, renumber);
    let end = end.min(count);
    let start = start.min(end);
    target.model.keep(
        |position| (start..end).contains(&position),
        start == 0,
        renumber,
    );
}

fn drop_at_an_end(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let target = &mut world.variables[at];
    let count = target.model.entries.len();
    let dropped = draw.pick(4);
    if draw.pick(2) == 0 {
        target.array.drop_last(dropped);
        let end = count.saturating_sub(dropped);
        target.model.keep(|position| position < end, true, false);
    } else {
        let renumber = draw.pick(2) == 1;
        target.array.drop_first(dropped, renumber);
        let whole = dropped.min(count) == 0;
        target
            .model
            .keep(|position| position >= dropped, whole, renumber);
    }
}

fn prepend(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let count = draw.pick(4);
    let (values, held) = world.values(draw, count);
    let target = &mut world.variables[at];
    let taken = target.array.prepend(values);
    assert!(taken.is_ok(), "no memory limit is set");
    target
        .model
        .entries
        .splice(0..0, held.into_iter().map(|value| (Vec::new(), value)));
    target.model.renumber();
}

fn replace_window(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let count = draw.pick(4);
    let (values, held) = world.values(draw, count);
    let target = &mut world.variables[at];
    let count = target.model.entries.len();
    let (start, end) = (draw.pick(count + 2), draw.pick(count + 2));
    let taken = target.array.replace_window(start, end, values);
    assert!(taken.is_ok(), "no memory limit is set");
    let end = end.min(count);
    let start = start.min(end);
    target.model.entries.splice(
        start..end,
        held.into_iter().map(|value| (Vec::new(), value)),
    );
    target.model.renumber();
}

fn permute(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let target = &mut world.variables[at];
    let count = target.model.entries.len();
    let mut plan: Vec<usize> = (0..count).collect();
    match draw.pick(4) {
        0 => {}
        1 => plan.reverse(),
        2 if count > 0 => plan.rotate_left(draw.pick(count)),
        _ => {
            for position in 0..count.min(8) {
                plan.swap(position, draw.pick(count));
            }
        }
    }
    let renumber = draw.pick(2) == 1;
    // A plan that names one position twice changes nothing.
    if count > 1 && draw.pick(6) == 5 {
        plan[0] = plan[1];
        assert!(!target.array.permute(&plan, renumber));
        return;
    }
    assert!(target.array.permute(&plan, renumber));
    let identity = plan.iter().enumerate().all(|(to, from)| to == *from);
    target.model.entries = plan
        .iter()
        .map(|from| target.model.entries[*from].clone())
        .collect();
    if renumber {
        target.model.renumber();
    } else {
        target.model.list &= identity;
    }
}

fn keep_by_mask(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let target = &mut world.variables[at];
    let renumber = draw.pick(2) == 1;
    let mut mask: Vec<bool> = target
        .model
        .entries
        .iter()
        .map(|_| draw.pick(3) != 0)
        .collect();
    if draw.pick(6) == 5 {
        mask.push(true);
        assert!(!target.array.keep_by_mask(&mask, renumber));
        return;
    }
    assert!(target.array.keep_by_mask(&mask, renumber));
    let at_the_end = mask.iter().skip_while(|kept| **kept).all(|kept| !*kept);
    target
        .model
        .keep(|position| mask[position], at_the_end, renumber);
}

fn rewrite_values(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let count = world.variables[at].model.entries.len();
    let (values, held) = world.values(draw, count);
    let target = &mut world.variables[at];
    assert!(target.array.rewrite_values(values).is_ok());
    for ((_, value), new) in target.model.entries.iter_mut().zip(held) {
        *value = new;
    }
}

fn rekey(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let target = &mut world.variables[at];
    let entries = std::mem::take(&mut target.model.entries);
    let keys: Vec<Vec<u8>> = if draw.pick(3) == 0 {
        // Keys a list takes one by one, the last of them a repeated one.
        let last = entries.len().saturating_sub(2);
        (0..entries.len())
            .map(|position| position.min(last).to_string().into_bytes())
            .collect()
    } else {
        entries.iter().map(|_| text_key(draw)).collect()
    };
    let taken = keys.iter().map(|key| NvsStr::new(key)).collect();
    assert!(target.array.rekey(taken).is_ok());
    let values = entries.into_iter().map(|(_, value)| value);
    target.model = Model::built(keys.into_iter().zip(values));
}

fn rename_and_overwrite(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let (value, held) = world.value(draw);
    let target = &mut world.variables[at];
    let from = some_key(draw, &target.model);
    let to = text_key(draw);
    let expected = target.model.get(&from).is_some() && target.model.get(&to).is_none();
    let renamed = target.array.rename(&from, NvsStr::new(&to));
    assert_eq!(renamed, expected, "a rename says whether it did");
    if renamed {
        if let Some(number) = integer(&to) {
            target.model.note(number);
        }
        let position = target.model.position(&from).expect("the key was there");
        target.model.entries[position].0.clone_from(&to);
        target.model.list = false;
    }
    match target.array.overwrite(&to, value) {
        Ok(()) => {
            *target
                .model
                .get_mut(&to)
                .expect("an overwrite found an absent key") = held;
        }
        Err(refused) => {
            release(refused);
            assert!(target.model.get(&to).is_none(), "an overwrite found no key");
        }
    }
}

/// Lends an entry as the ownership pass does: the array becomes the sole
/// owner, another holder takes the entry's one reference, and a new value is
/// written where the entry was.
fn lend(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let (value, held) = world.value(draw);
    let target = &mut world.variables[at];
    let key = some_key(draw, &target.model);
    let Some(entry) = target.model.get_mut(&key) else {
        release(value);
        return;
    };
    target.array.sole();
    let mut taker = NvsArray::with_capacity(1);
    taker.append(target.array.get(&key).expect("the model has this key"));
    let lent = match integer(&key) {
        Some(number) if draw.pick(2) == 0 => Lent::Index(number),
        _ => Lent::Key(NvsStr::new(&key)),
    };
    target.array.set_lent(lent, value);
    let old = std::mem::replace(entry, held);
    assert!(
        taker.get_index(0).is_some_and(|taken| old.is(taken)),
        "the lent entry changed"
    );
}

/// The calls that change only the room or the next key.
fn room(world: &mut World, draw: &mut Draw<'_>) {
    let (at, other) = (world.pick(draw), world.pick(draw));
    let other = world.variables[other].share();
    let target = &mut world.variables[at];
    match draw.pick(4) {
        0 => assert!(target.array.try_reserve(draw.pick(40))),
        1 => assert!(target.array.reserve_within_budget(draw.pick(40))),
        2 => target.array.sole(),
        _ => {
            target.array.keep_append_index_of(&other.array);
            if let Some(next) = other.model.next {
                target.model.note(next.saturating_sub(1));
            }
        }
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
        let saved = crate::tests::seeds("runtime_arrays")
            .into_iter()
            .map(|seed| std::fs::read(seed).expect("a readable seed"));
        (0..SEEDS)
            .map(|seed| input(seed, BYTES))
            .chain(saved)
            .collect()
    }

    #[test]
    fn runtime_ops_arrays_match_the_model() {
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
    fn runtime_ops_arrays_free_everything() {
        for (at, sequence) in sequences().iter().enumerate() {
            assert_eq!(left_over(sequence), 0, "sequence {at} left bytes behind");
        }
    }
}
