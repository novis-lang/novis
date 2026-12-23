//! Random runs of object and value operations against a map of owners.
//!
//! A [`World`] has a few variables. Each is a [`Cell`], and the [`Model`] has
//! the value it must be. The model keeps every object under a number, with the
//! values of its slots. An object is alive while a variable, a slot of a living
//! object or a filed value names it, and the model counts those names again
//! after each step.
//!
//! **A destructor is a class's `free` hook.** Novis has no destructors
//! (`rule:classes/no-destructors`), and this hook is the native code that runs
//! as a count reaches zero. After each step the hooks that ran must be exactly
//! the objects the model lost in it, each once. A `Keeper`'s hook also drops a
//! value filed for the object, so it changes the graph inside a release.
//!
//! **A cycle ends in the collector or with the context.** [`collect`] passes a
//! memory limit, which is what starts a collection. A cycle left at the end is
//! freed by the context's teardown, which runs no hook.
//!
//! **A variable is a one-entry array.** No safe call takes a second reference
//! to an object, so a variable shares or copies the array that has the
//! reference. The same gap leaves out the raw `clone`, so [`copy_graph`] is the
//! copy a sequence makes.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock};

use nvs_runtime::graph::{Receiving, copy_graph_to};
use nvs_runtime::revoke::HIDDEN_SLOT_NAME;
use nvs_runtime::{
    ClassTable, Ctx, ErrorClass, InputValues, NvsArray, OwnedValue, SafepointFlags, Tag, Value,
    call_erased_method, read_erased_property_owned, write_erased_property,
};

use crate::programs::Draw;

/// The check: runs the object operations `data` names, compares the graph and
/// the hooks that ran with the model after each one, and panics on a difference
/// or a leak.
pub fn runtime_objects(data: &[u8]) {
    assert_eq!(
        left_over(data),
        0,
        "this run of object operations left bytes behind"
    );
}

/// The bytes the sequence `data` names left behind.
fn left_over(data: &[u8]) -> isize {
    // The process keeps the classes, and the first context makes bytes that
    // are kept after it ends.
    LazyLock::force(&CLASSES);
    drop(Ctx::buffered());
    super::left_over(data, |draw| {
        run(draw);
    })
}

/// How many variables a sequence has.
const VARIABLES: usize = 5;

/// The most objects alive at once. A step that could pass it does nothing.
const MOST: usize = 24;

/// The most values, at every depth, one variable has.
const LARGEST: usize = 12;

/// The properties of every class.
const SLOTS: [&str; 2] = ["left", "right"];

/// The three classes: a plain one, one whose hook drops a filed value, and a
/// revocable one.
const NAMES: [&str; 3] = ["Node", "Keeper", "Ticket"];
const KEEPER: usize = 1;
const TICKET: usize = 2;

/// The classes, and a handle on their table.
static CLASSES: LazyLock<ErrorClass> = LazyLock::new(|| {
    let mut table = ClassTable::new();
    let node = table.define(NAMES[0], &SLOTS, &[]);
    let keeper = table.define(NAMES[KEEPER], &SLOTS, &[]);
    let ticket = table.define(NAMES[TICKET], &[HIDDEN_SLOT_NAME, SLOTS[0], SLOTS[1]], &[]);
    table.set_revocable(ticket);
    for class in [node, keeper, ticket] {
        table.set_free(class, freed);
    }
    ErrorClass::new(Arc::new(table), node)
});

thread_local! {
    /// The addresses whose hook ran since the last look.
    static FREED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };

    /// The value filed for a `Keeper`, by the object's address.
    static FILED: RefCell<BTreeMap<usize, Cell>> = const { RefCell::new(BTreeMap::new()) };
}

/// Every class's `free` hook: notes the object, and drops what is filed for it.
fn freed(_: &mut Ctx, object: Value) {
    let at = address(object).expect("a hook is given an object");
    FREED.with_borrow_mut(|freed| freed.push(at));
    // The value leaves the table first: its release may run this hook again.
    let filed = FILED.with_borrow_mut(|filed| filed.remove(&at));
    drop(filed);
}

/// Where the object `value` names is. It is compared and never read through.
fn address(value: Value) -> Option<usize> {
    value.obj_ptr().map(|at| at as usize)
}

/// One owned value: an array whose entry `0` has the reference.
#[derive(Clone)]
struct Cell(OwnedValue);

impl Cell {
    /// Takes over the one reference `value` has.
    fn own(value: Value) -> Self {
        let mut array = NvsArray::new();
        array.append(value);
        Self(array.into())
    }

    /// The value, borrowed.
    fn get(&self) -> Value {
        let array = self.0.get();
        let array = array.as_array().expect("a cell is an array");
        array.get_index(0).expect("a cell has one entry")
    }

    /// The same value with a reference of its own.
    fn second(&self) -> Self {
        let array = self.0.get();
        let mut array = NvsArray::clone(&array.as_array().expect("a cell is an array"));
        array.sole();
        Self(array.into())
    }
}

/// A value as the model has it.
#[derive(Clone, Debug, PartialEq)]
enum Held {
    Null,
    Int(i64),
    Text(&'static str),
    Object(usize),
    List(Vec<Held>),
}

impl Held {
    /// Adds the number of each object this value names to `names`.
    fn names(&self, names: &mut Vec<usize>) {
        match self {
            Self::Object(id) => names.push(*id),
            Self::List(items) => items.iter().for_each(|item| item.names(names)),
            Self::Null | Self::Int(_) | Self::Text(_) => {}
        }
    }

    fn weight(&self) -> usize {
        match self {
            Self::List(items) => 1 + items.iter().map(Self::weight).sum::<usize>(),
            _ => 1,
        }
    }

    /// The same value with each object replaced as `copies` says.
    fn copied(&self, copies: &BTreeMap<usize, usize>) -> Self {
        match self {
            Self::Object(id) => Self::Object(copies[id]),
            Self::List(items) => Self::List(items.iter().map(|item| item.copied(copies)).collect()),
            other => other.clone(),
        }
    }
}

/// An object as the model has it.
#[derive(Clone, Debug)]
struct Object {
    class: usize,
    slots: [Held; 2],
    filed: Held,
    revoked: bool,
    /// Where the runtime has it, once a comparison reached it.
    at: Option<usize>,
}

/// The variables, and every living object under its number.
#[derive(Clone, Debug)]
struct Model {
    variables: Vec<Held>,
    objects: BTreeMap<usize, Object>,
    next: usize,
    /// Whether a refused graph copy may have left a cycle of its own copies
    /// behind. Nothing names them, so only a collection or the teardown frees
    /// them, and the model has no number for them.
    strays: bool,
}

impl Model {
    fn add(&mut self, object: Object) -> usize {
        self.next += 1;
        self.objects.insert(self.next, object);
        self.next
    }

    /// Every name of an object, one per owner.
    fn owners(&self) -> Vec<usize> {
        let mut names = Vec::new();
        for held in &self.variables {
            held.names(&mut names);
        }
        for object in self.objects.values() {
            object.slots.iter().for_each(|slot| slot.names(&mut names));
            object.filed.names(&mut names);
        }
        names
    }

    /// Removes each object with no owner, until every one has an owner, and
    /// gives where the removed ones were.
    fn settle(&mut self) -> Vec<usize> {
        let mut gone = Vec::new();
        loop {
            let owners = self.owners();
            let dead: Vec<usize> = (self.objects.keys().copied())
                .filter(|id| !owners.contains(id))
                .collect();
            if dead.is_empty() {
                return gone;
            }
            gone.extend(dead.iter().map(|id| self.remove(*id)));
        }
    }

    /// Removes one object, and gives where it was.
    fn remove(&mut self, id: usize) -> usize {
        let object = self.objects.remove(&id).expect("a living object");
        object.at.expect("a comparison reached every object")
    }

    /// The objects `from` reaches through slots, itself included.
    fn reached(&self, mut from: Vec<usize>) -> BTreeSet<usize> {
        let mut seen = BTreeSet::new();
        while let Some(id) = from.pop() {
            if seen.insert(id) {
                let slots = &self.objects[&id].slots;
                slots.iter().for_each(|slot| slot.names(&mut from));
            }
        }
        seen
    }

    /// The objects only a cycle keeps alive. A filed value is outside every
    /// object, so what it names is no garbage.
    fn garbage(&self) -> BTreeSet<usize> {
        let mut roots = Vec::new();
        self.variables
            .iter()
            .for_each(|held| held.names(&mut roots));
        self.objects
            .values()
            .for_each(|object| object.filed.names(&mut roots));
        let live = self.reached(roots);
        (self.objects.keys().copied())
            .filter(|id| !live.contains(id))
            .collect()
    }
}

/// Everything one sequence has alive.
struct World {
    variables: Vec<Cell>,
    model: Model,
    /// The context a call is given. The objects are on the list of another one,
    /// which is the current context while a step runs.
    ctx: Ctx,
}

impl World {
    fn pick(&self, draw: &mut Draw<'_>) -> usize {
        draw.pick(self.variables.len())
    }

    fn put(&mut self, at: usize, cell: Cell, held: Held) {
        self.model.variables[at] = held;
        self.variables[at] = cell;
    }

    /// A variable that is an object, and the object's number: the first one
    /// from a drawn place on.
    fn object(&self, draw: &mut Draw<'_>) -> Option<(usize, usize)> {
        let from = self.pick(draw);
        (0..VARIABLES)
            .map(|step| (from + step) % VARIABLES)
            .find_map(|at| match self.model.variables[at] {
                Held::Object(id) => Some((at, id)),
                _ => None,
            })
    }

    /// Compares everything the variables reach with the model.
    fn compare(&mut self) {
        let mut seen = BTreeSet::new();
        let owners = self.model.owners();
        for (cell, held) in self.variables.iter().zip(self.model.variables.clone()) {
            // Only here: inside a comparison, the read of a property has a
            // reference too. Owners that share an array are one reference.
            if let Held::Object(id) = held {
                let owners = owners.iter().filter(|name| **name == id).count();
                let count = cell.get().refcount().expect("an object has a count");
                assert!(
                    (1..=owners).contains(&count),
                    "object {id} has a count of {count}, and {owners} owners"
                );
            }
            compare(&mut self.ctx, &mut self.model, &mut seen, &held, cell.get());
        }
    }
}

/// Compares `value` with `held`, and each object it reaches once.
fn compare(
    ctx: &mut Ctx,
    model: &mut Model,
    seen: &mut BTreeSet<usize>,
    held: &Held,
    value: Value,
) {
    let id = match held {
        Held::Null => return assert_eq!(value.tag(), Some(Tag::Null)),
        Held::Int(number) => return assert_eq!(value.as_int(), Some(*number)),
        Held::Text(text) => return assert_eq!(value.as_text(), Some(*text)),
        Held::List(items) => {
            let array = value.as_array().expect("the model has a list here");
            assert_eq!(array.count(), items.len(), "the length of a list");
            for (at, item) in items.iter().enumerate() {
                let at = i64::try_from(at).expect("a short list");
                let entry = array.get_index(at).expect("a list has every index");
                compare(ctx, model, seen, item, entry);
            }
            return;
        }
        Held::Object(id) => *id,
    };
    let at = address(value).expect("the model has an object here");
    let known = model.objects[&id].at;
    if known.is_none() {
        let taken = model.objects.values().any(|other| other.at == Some(at));
        assert!(!taken, "two living objects are at one address");
    }
    assert_eq!(known.unwrap_or(at), at, "object {id} is another object");
    model.objects.get_mut(&id).expect("a living object").at = Some(at);
    if !seen.insert(id) {
        return;
    }

    let object = model.objects[&id].clone();
    assert_eq!(value.class_name().as_deref(), Some(NAMES[object.class]));
    if object.class == TICKET {
        let revoked = call_erased_method(ctx, value, "isRevoked", &[]);
        let revoked = revoked
            .expect("a revocable class has `isRevoked`")
            .as_bool();
        assert_eq!(revoked, Some(object.revoked), "object {id} is revoked");
    }
    for (name, slot) in SLOTS.iter().zip(&object.slots) {
        match read_erased_property_owned(ctx, value, name) {
            Ok(read) => {
                assert!(!object.revoked, "a revoked object was read");
                let read = Cell::own(read);
                compare(ctx, model, seen, slot, read.get());
            }
            Err(_) => assert!(object.revoked, "object {id} has no `{name}`"),
        }
    }
}

/// The addresses whose hook ran since the last call, sorted.
fn hooks() -> Vec<usize> {
    let mut freed = FREED.take();
    freed.sort_unstable();
    freed
}

/// Checks that the hooks that ran are those of the objects the model lost.
fn settle(model: &mut Model, trace: &[&str]) -> usize {
    let mut gone = model.settle();
    gone.sort_unstable();
    assert_eq!(hooks(), gone, "the hooks that ran after {trace:?}");
    gone.len()
}

/// A step's name, and the operation it makes.
type Step = (&'static str, fn(&mut World, &mut Draw<'_>));

/// Every operation but [`collect`], which needs the current context itself.
const OPERATIONS: [Step; 17] = [
    ("new", new),
    ("new", new),
    ("scalar", scalar),
    ("share", share),
    ("second reference", second),
    ("move", take),
    ("swap", swap),
    ("drop", empty),
    ("read", read),
    ("write", write),
    ("write", write),
    ("write", write),
    ("move into a property", write_moved),
    ("list", list),
    ("element", element),
    ("copy the graph", copy_graph),
    ("file", file),
];

/// The steps past [`OPERATIONS`], in the order [`run`] counts them.
const OTHERS: [&str; 2] = ["revoke", "collect"];

/// How often a sequence made each operation, and how many hooks ran.
struct Made {
    steps: [usize; OPERATIONS.len() + OTHERS.len()],
    hooks: usize,
    collected: usize,
}

/// Runs the sequence `draw` names.
fn run(draw: &mut Draw<'_>) -> Made {
    let mut home = Ctx::buffered();
    home.set_memory_limit(0);
    let mut ctx = Ctx::buffered();
    ctx.set_memory_limit(0);
    ctx.set_runtime_error_class(CLASSES.clone());
    let mut world = World {
        variables: (0..VARIABLES).map(|_| Cell::own(Value::null())).collect(),
        model: Model {
            variables: vec![Held::Null; VARIABLES],
            objects: BTreeMap::new(),
            next: 0,
            strays: false,
        },
        ctx,
    };
    let mut made = Made {
        steps: [0; OPERATIONS.len() + OTHERS.len()],
        hooks: 0,
        collected: 0,
    };
    let mut trace = Vec::new();
    while !draw.is_used_up() && trace.len() < super::STEPS {
        let at = draw.pick(made.steps.len());
        made.steps[at] += 1;
        if let Some((name, operation)) = OPERATIONS.get(at) {
            trace.push(*name);
            home.enter(|| operation(&mut world, draw));
        } else if at == OPERATIONS.len() {
            trace.push(OTHERS[0]);
            home.enter(|| revoke(&mut world, draw));
        } else {
            trace.push(OTHERS[1]);
            made.collected += collect(&mut home, &mut world.model, &trace);
        }
        made.hooks += settle(&mut world.model, &trace);
        home.enter(|| world.compare());
        assert!(hooks().is_empty(), "a read freed an object after {trace:?}");
    }
    let World {
        variables,
        mut model,
        ctx,
    } = world;
    home.enter(|| drop(variables));
    model.variables.clear();
    made.hooks += settle(&mut model, &trace);
    let filed = FILED.take();
    home.enter(|| drop(filed));
    for object in model.objects.values_mut() {
        object.filed = Held::Null;
    }
    made.hooks += settle(&mut model, &trace);
    drop(ctx);
    // What is left is in a cycle, and the teardown frees it with no hook.
    drop(home);
    assert!(hooks().is_empty(), "a teardown ran a hook after {trace:?}");
    made
}

/// Makes `home` collect, and gives how many objects that freed.
///
/// Exactly the garbage must be freed, an object behind an array that several
/// slots share included.
fn collect(home: &mut Ctx, model: &mut Model, trace: &[&str]) -> usize {
    home.set_memory_limit(1);
    let past = home.memory_breach().is_some();
    home.request_safepoint(SafepointFlags::COLLECT);
    // The status is the limit's own, which the objects left alive still pass.
    let _ = nvs_runtime::call(
        nvs_runtime::helpers::nvs_value_truthy::HELPER,
        home,
        &[Value::null()],
    );
    drop(home.take_pending());
    home.set_memory_limit(0);

    let garbage = model.garbage();
    let mut after = model.clone();
    let mut expected: Vec<usize> = garbage.iter().map(|id| after.remove(*id)).collect();
    // A dead `Keeper`'s hook drops its filed value, which may free more.
    expected.extend(after.settle());
    expected.sort_unstable();
    let mut ran = hooks();
    if model.strays {
        // An address the model does not have is a copy a refusal left.
        let known: BTreeSet<usize> = model.objects.values().filter_map(|o| o.at).collect();
        ran.retain(|at| known.contains(at));
        model.strays = !past;
    }
    if past {
        assert_eq!(ran, expected, "the objects collected after {trace:?}");
    } else {
        assert!(ran.is_empty(), "no limit was passed after {trace:?}");
    }
    let before = model.objects.len();
    model
        .objects
        .retain(|_, object| object.at.is_none_or(|at| !ran.contains(&at)));
    assert_eq!(
        before - model.objects.len(),
        ran.len(),
        "a hook ran twice after {trace:?}"
    );
    ran.len()
}

fn new(world: &mut World, draw: &mut Draw<'_>) {
    let (at, class) = (world.pick(draw), draw.pick(NAMES.len()));
    if world.model.objects.len() >= MOST {
        return;
    }
    let mut inputs = InputValues::new();
    let object = inputs
        .object(&mut world.ctx, NAMES[class], &[])
        .expect("a class with no constructor");
    let list = inputs.list(&[object]);
    let list = inputs.get(list);
    let cell = Cell(NvsArray::clone(&list.as_array().expect("a list")).into());
    drop(inputs);
    let id = world.model.add(Object {
        class,
        slots: [Held::Null, Held::Null],
        filed: Held::Null,
        revoked: false,
        at: None,
    });
    world.put(at, cell, Held::Object(id));
}

fn scalar(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    let (value, held) = match draw.pick(3) {
        0 => (OwnedValue::null(), Held::Null),
        1 => (OwnedValue::int(7), Held::Int(7)),
        _ => (OwnedValue::text("text"), Held::Text("text")),
    };
    world.put(at, Cell::own(value.into_raw()), held);
}

/// A variable that shares the storage of another one.
fn share(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    let held = world.model.variables[from].clone();
    world.put(to, world.variables[from].clone(), held);
}

fn second(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    let held = world.model.variables[from].clone();
    world.put(to, world.variables[from].second(), held);
}

/// Moves a variable into another one, and leaves `null`.
fn take(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    let cell = std::mem::replace(&mut world.variables[from], Cell::own(Value::null()));
    let held = std::mem::replace(&mut world.model.variables[from], Held::Null);
    world.put(to, cell, held);
}

fn swap(world: &mut World, draw: &mut Draw<'_>) {
    let (a, b) = (world.pick(draw), world.pick(draw));
    world.variables.swap(a, b);
    world.model.variables.swap(a, b);
}

fn empty(world: &mut World, draw: &mut Draw<'_>) {
    let at = world.pick(draw);
    world.put(at, Cell::own(Value::null()), Held::Null);
}

fn read(world: &mut World, draw: &mut Draw<'_>) {
    let (to, slot) = (world.pick(draw), draw.pick(SLOTS.len()));
    let Some((from, id)) = world.object(draw) else {
        return;
    };
    let receiver = world.variables[from].get();
    if let Ok(value) = read_erased_property_owned(&mut world.ctx, receiver, SLOTS[slot]) {
        let held = world.model.objects[&id].slots[slot].clone();
        world.put(to, Cell::own(value), held);
    }
}

/// Writes a variable into a property, and says whether the object took it.
fn write_from(world: &mut World, draw: &mut Draw<'_>) -> Option<usize> {
    let (from, slot, hint) = (world.pick(draw), draw.pick(SLOTS.len()), draw.pick(4));
    let (to, id) = world.object(draw)?;
    let (receiver, value) = (world.variables[to].get(), world.variables[from].get());
    let name = SLOTS[slot];
    let written = write_erased_property(&mut world.ctx, receiver, name, hint, true, value);
    let object = world.model.objects.get_mut(&id).expect("a living object");
    assert_eq!(written.is_err(), object.revoked, "a write of `{name}`");
    if object.revoked {
        return None;
    }
    object.slots[slot] = world.model.variables[from].clone();
    Some(from)
}

fn write(world: &mut World, draw: &mut Draw<'_>) {
    write_from(world, draw);
}

/// Writes a variable into a property and empties it, so the property has the
/// reference. This is how an object ends with no owner but a cycle.
fn write_moved(world: &mut World, draw: &mut Draw<'_>) {
    if let Some(from) = write_from(world, draw) {
        world.put(from, Cell::own(Value::null()), Held::Null);
    }
}

/// Moves a reference to each of a few variables into one new array.
fn list(world: &mut World, draw: &mut Draw<'_>) {
    let to = world.pick(draw);
    let (mut array, mut held) = (NvsArray::new(), Vec::new());
    for _ in 0..draw.pick(4) {
        let from = world.pick(draw);
        array.append(world.variables[from].0.clone().into_raw());
        held.push(Held::List(vec![world.model.variables[from].clone()]));
    }
    let held = Held::List(held);
    if held.weight() <= LARGEST {
        world.put(to, Cell::own(OwnedValue::from(array).into_raw()), held);
    }
}

/// Takes one element out of a list. Each one is a cell already.
fn element(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    let Held::List(items) = &world.model.variables[from] else {
        return;
    };
    if items.is_empty() {
        return;
    }
    let at = draw.pick(items.len());
    let Held::List(inner) = &items[at] else {
        unreachable!("a list has cells")
    };
    let held = inner[0].clone();
    let value = world.variables[from].get();
    let entry = value
        .as_array()
        .and_then(|array| array.get_index(i64::try_from(at).expect("a short list")))
        .expect("the model has this element");
    let cell = Cell(NvsArray::clone(&entry.as_array().expect("a cell")).into());
    world.put(to, cell, held);
}

/// Copies everything a variable reaches (`rule:classes/graph-copy`). A graph
/// with a revoked object is refused, and frees what it had copied.
fn copy_graph(world: &mut World, draw: &mut Draw<'_>) {
    let (from, to) = (world.pick(draw), world.pick(draw));
    let mut names = Vec::new();
    world.model.variables[from].names(&mut names);
    let reached = world.model.reached(names);
    if world.model.objects.len() + reached.len() > MOST {
        return;
    }
    let refused = reached.iter().any(|id| world.model.objects[id].revoked);
    // The reference the copy takes is a second one, so it adopts nothing.
    let source = world.variables[from].0.clone().into_raw();
    let copied = copy_graph_to(source, &Receiving::of(Some(&CLASSES), None));
    assert_eq!(copied.is_err(), refused, "a copy of a revoked object");
    let Ok(copied) = copied else {
        let living: Vec<usize> = world.model.objects.values().filter_map(|o| o.at).collect();
        assert!(
            hooks().iter().all(|at| !living.contains(at)),
            "a refused copy freed its source"
        );
        world.model.strays = true;
        return;
    };
    let copied = Cell(copied_array(copied));
    let copies: BTreeMap<usize, usize> = reached
        .iter()
        .map(|id| (*id, world.model.add(world.model.objects[id].clone())))
        .collect();
    for (old, new) in &copies {
        let slots = world.model.objects[old].slots.clone();
        let object = world.model.objects.get_mut(new).expect("just added");
        object.slots = slots.map(|slot| slot.copied(&copies));
        object.filed = Held::Null;
        object.at = None;
    }
    let held = world.model.variables[from].copied(&copies);
    world.put(to, copied, held);
}

/// The handle on the array a graph copy returned.
fn copied_array(copied: Value) -> OwnedValue {
    let holder = Cell::own(copied);
    let array = holder.get();
    let array = NvsArray::clone(&array.as_array().expect("a copy of a cell"));
    array.into()
}

/// Files a variable's value for a `Keeper`, whose hook drops it.
fn file(world: &mut World, draw: &mut Draw<'_>) {
    let from = world.pick(draw);
    let Some((at, id)) = world.object(draw) else {
        return;
    };
    if world.model.objects[&id].class != KEEPER {
        return;
    }
    let place = address(world.variables[at].get()).expect("an object");
    let filed = world.variables[from].second();
    let old = FILED.with_borrow_mut(|table| table.insert(place, filed));
    let held = world.model.variables[from].clone();
    world.model.objects.get_mut(&id).expect("alive").filed = held;
    drop(old);
}

/// Revokes an object of the revocable class. Its slots stay, and every later
/// use of it is an error.
fn revoke(world: &mut World, draw: &mut Draw<'_>) {
    let Some((at, id)) = world.object(draw) else {
        return;
    };
    let object = world.model.objects.get_mut(&id).expect("a living object");
    if object.class != TICKET {
        return;
    }
    let receiver = world.variables[at].get();
    let revoked = call_erased_method(&mut world.ctx, receiver, "revoke", &[]);
    assert!(revoked.is_ok(), "`revoke` is allowed twice");
    object.revoked = true;
}

#[cfg(test)]
mod tests {
    use super::{CLASSES, OPERATIONS, OTHERS, left_over, run};
    use crate::programs::{Draw, input};

    /// How many fixed sequences a test runs, and the bytes of each.
    const SEEDS: u64 = if cfg!(miri) { 4 } else { 256 };
    const BYTES: usize = 1024;

    /// The fixed sequences, and the saved inputs of the target.
    fn sequences() -> Vec<Vec<u8>> {
        let saved = crate::tests::seeds("runtime_objects")
            .into_iter()
            .map(|seed| std::fs::read(seed).expect("a readable seed"));
        (0..SEEDS)
            .map(|seed| input(seed, BYTES))
            .chain(saved)
            .collect()
    }

    #[test]
    fn runtime_ops_objects_match_the_model() {
        std::sync::LazyLock::force(&CLASSES);
        let mut steps = [0; OPERATIONS.len() + OTHERS.len()];
        let (mut hooks, mut collected) = (0, 0);
        for sequence in sequences() {
            let made = run(&mut Draw::new(&sequence));
            for (total, count) in steps.iter_mut().zip(made.steps) {
                *total += count;
            }
            hooks += made.hooks;
            collected += made.collected;
        }
        let names = OPERATIONS.iter().map(|(name, _)| *name).chain(OTHERS);
        for (name, count) in names.zip(steps) {
            assert!(count > 0, "no sequence made the operation `{name}`");
        }
        assert!(hooks > 0, "no sequence freed an object");
        assert!(collected > 0, "no sequence collected a cycle");
    }

    #[test]
    fn runtime_ops_objects_free_everything() {
        for (at, sequence) in sequences().iter().enumerate() {
            assert_eq!(left_over(sequence), 0, "sequence {at} left bytes behind");
        }
    }
}
