//! `PropertyChangeObserver`: `onPropertyChanged` runs after a write that
//! changed a property's value by `==`, as the last step of
//! `rule:classes/property-observer-pipeline`, and a write that stores an equal
//! value calls nothing.
//!
//! See `tests/common/mod.rs` for the shared fixtures and for why these go
//! through the real pipeline.

mod common;

use common::*;
use nvs_ir::ir::{BinOp, Helper, InstKind, Terminator};

/// A write of a different value reports the property's name and its new value,
/// for every kind of representation a property may have.
#[test]
fn a_write_of_a_different_value_calls_on_property_changed() {
    let source = "<?nvs
enum Status { Open, Closed }
final class Order implements PropertyChangeObserver {
    public int $count = 1;
    public float $weight = 1.5;
    public bool $paid = false;
    public string $note = \"a\";
    public decimal $total = 1.10;
    public array<int> $lines = [1];
    public ?string $code = null;
    public mixed $extra;
    public Status $status = Status::Open;
    public function constructor() { $this->extra = 1; }
    public function onPropertyChanged(string $name, mixed $value): void {
        echo $name, \"/\";
        if ($name == \"count\") { echo Core\\Json::encode($value), \"/\"; }
    }
}
Order $o = new Order();
$o->count = 2;
$o->count++;
$o->count += 4;
$o->weight = 2.5;
$o->paid = true;
$o->note = \"b\";
$o->note .= \"c\";
$o->total = 1.20;
$o->lines = [1, 2];
$o->code = \"x\";
$o->code = null;
$o->extra = \"1\";
$o->status = Status::Closed;
echo $o->count, $o->note;
";
    assert_eq!(
        output_of(source),
        "extra/count/2/count/3/count/7/weight/paid/note/note/total/lines/code/code/extra/status/7bc"
    );
}

/// A write of an equal value calls nothing: the same number, a string and an
/// array built again, a `decimal` of another scale, and `null` over `null`.
/// `NAN` is not equal to itself, so writing it again is a change.
#[test]
fn a_write_of_an_equal_value_calls_nothing() {
    let source = "<?nvs
enum Status { Open, Closed }
final class Order implements PropertyChangeObserver {
    public int $count = 1;
    public float $weight = 1.5;
    public float $ratio = 0.0;
    public string $note = \"ab\";
    public decimal $total = 1.10;
    public array<int> $lines = [1, 2];
    public ?string $code = null;
    public mixed $extra;
    public Status $status = Status::Open;
    public secret string $token = \"key\";
    public function constructor() { $this->extra = 1; }
    public function onPropertyChanged(string $name, mixed $value): void { echo $name, \"/\"; }
}
Order $o = new Order();
string $a = \"a\";
$o->count = 1;
$o->weight = 1.5;
$o->ratio = -0.0;
$o->note = $a . \"b\";
$o->note = $o->note;
$o->total = 1.1000;
$o->lines = [1, $o->count + 1];
$o->code = null;
$o->extra = 1;
$o->status = Status::Open;
$o->token = \"key\";
echo \"|\";
$o->token = \"other\";
$o->ratio = Core\\Math::NAN;
$o->ratio = Core\\Math::NAN;
echo $o->note;
";
    assert_eq!(output_of(source), "extra/|token/ratio/ratio/ab");
}

/// The write that gives a property its first value is a change, with no
/// `null` invented for the empty slot: a constructor's store and a `lateinit`
/// property's first write, a zero and a `null` included.
#[test]
fn the_first_write_is_always_a_change() {
    let source = "<?nvs
final class Contact implements PropertyChangeObserver {
    public string $name;
    public int $age;
    public lateinit ?string $mail;
    public lateinit int $visits;
    public function constructor(string $name) {
        $this->name = $name;
        $this->age = 0;
    }
    public function onPropertyChanged(string $name, mixed $value): void {
        echo $name, \"=\", Core\\Json::encode($value), \"/\";
    }
}
Contact $c = new Contact(\"\");
$c->mail = null;
$c->visits = 0;
echo \"|\";
$c->name = \"\";
$c->age = 0;
$c->mail = null;
$c->visits = 0;
echo \"done\";
";
    assert_eq!(
        output_of(source),
        "name=\"\"/age=0/mail=null/visits=0/|done"
    );
}

/// A promoted constructor parameter is its property's first write, so it is a
/// change, after `onPropertySet`.
#[test]
fn a_promoted_constructor_store_is_a_change() {
    let source = "<?nvs
final class Contact implements PropertyObserver, PropertyChangeObserver {
    public function constructor(public string $name, public int $age) {}
    public function onPropertyGet(string $name, mixed $value): void {}
    public function onPropertySet(string $name, mixed $value): void { echo \"set \", $name, \"/\"; }
    public function onPropertyChanged(string $name, mixed $value): void { echo \"changed \", $name, \"/\"; }
}
Contact $c = new Contact(\"ada\", 0);
echo $c->name;
";
    assert_eq!(
        output_of(source),
        "set name/changed name/set age/changed age/ada"
    );
}

/// A hooked write is compared by what the hook stored and not by what the
/// caller wrote, and a hook that keeps the old value reports nothing. The receiver
/// of the last write has no other owner, so the steps after the hook need a
/// reference of their own.
#[test]
fn a_set_hook_is_compared_by_what_it_stored() {
    let source = "<?nvs
final class Contact implements PropertyChangeObserver {
    public string $name {
        set(string $value) {
            if ($value == \"keep\") { echo \"kept/\"; $this->name = $this->name; return; }
            $this->name = Core\\Str::lower($value);
        }
    }
    public function constructor() { $this->name = \"ada\"; }
    public static function make(): Contact { return new Contact(); }
    public function onPropertyChanged(string $name, mixed $value): void {
        echo $name, \"=\", Core\\Json::encode($value), \"/\";
    }
}
Contact $c = new Contact();
$c->name = \"ADA\";
echo \"|\";
$c->name = \"BOB\";
$c->name = \"keep\";
echo $c->name, \"/\";
Contact::make()->name = \"EVE\";
";
    assert_eq!(
        output_of(source),
        "name=\"ada\"/|name=\"bob\"/kept/bob/name=\"ada\"/name=\"eve\"/"
    );
}

/// A write through a `mixed` receiver and one through `Core\Reflect` report
/// what a compiled write reports, for a plain, a hooked, a `lateinit` and a
/// `secret` property.
#[test]
fn an_erased_write_reports_a_change_like_a_compiled_one() {
    let class = "<?nvs
final class Contact implements PropertyObserver, PropertyChangeObserver {
    public string $name = \"ada\";
    public string $city {
        set(string $value) { $this->city = Core\\Str::lower($value); }
    }
    public lateinit int $visits;
    public secret string $token = \"key\";
    public function constructor() { $this->city = \"rome\"; }
    public function onPropertyGet(string $name, mixed $value): void {}
    public function onPropertySet(string $name, mixed $value): void { echo \"set \", $name, \"/\"; }
    public function onPropertyChanged(string $name, mixed $value): void { echo \"changed \", $name, \"/\"; }
}
";
    let writes = "
$c->name = \"ada\";
$c->name = \"bob\";
$c->city = \"ROME\";
$c->city = \"Oslo\";
$c->visits = 0;
$c->visits = 0;
$c->token = \"key\";
$c->token = \"new\";
";
    let expected = "set city/changed city/set name/set name/changed name/set city/set city/changed city/\
                    set visits/changed visits/set visits/set token/set token/changed token/";
    for declared in ["Contact", "mixed"] {
        let source = format!("{class}{declared} $c = new Contact();{writes}");
        assert_eq!(output_of(&source), expected, "through `{declared}`");
    }
    let source = format!(
        "{class}Contact $c = new Contact();
var $info = Core\\Reflect::forObject($c);
$info->set($c, \"name\", \"ada\");
$info->set($c, \"name\", \"bob\");
$info->set($c, \"city\", \"ROME\");
$info->set($c, \"city\", \"Oslo\");
"
    );
    assert_eq!(
        output_of(&source),
        "set city/changed city/set name/set name/changed name/set city/set city/changed city/"
    );
}

/// `onPropertySet` runs before `onPropertyChanged`, and its throw fails the
/// write before the second step, after the store. An `onPropertySet` that
/// writes the property again does not free the value the outer write reports.
#[test]
fn on_property_set_runs_first_and_its_throw_skips_the_change() {
    let class = "<?nvs
final class Contact implements PropertyObserver, PropertyChangeObserver {
    public string $name = \"ada\";
    public bool $again = false;
    public function onPropertyGet(string $name, mixed $value): void {}
    public function onPropertySet(string $name, mixed $value): void {
        if ($name != \"name\") { return; }
        echo \"set \", Core\\Json::encode($value), \"/\";
        if ($value is string && $value == \"bad\") { throw new LogicError(\"no\"); }
        if ($this->again) { $this->again = false; $this->name = \"inner\"; }
    }
    public function onPropertyChanged(string $name, mixed $value): void {
        if ($name != \"name\") { return; }
        echo \"changed \", Core\\Json::encode($value), \"/\";
    }
}
";
    for declared in ["Contact", "mixed"] {
        let source = format!(
            "{class}Contact $c = new Contact();
{declared} $w = $c;
string $tail = \"b\";
$w->name = \"bo\" . $tail;
try {{ $w->name = \"bad\"; }} catch (LogicError $e) {{ echo \"stopped/\"; }}
echo $c->name, \"|\";
$c->again = true;
$w->name = \"outer\" . $tail;
echo $c->name;
"
        );
        assert_eq!(
            output_of(&source),
            "set \"bob\"/changed \"bob\"/set \"bad\"/stopped/bad|\
             set \"outerb\"/set \"inner\"/changed \"inner\"/changed \"outerb\"/inner",
            "through `{declared}`"
        );
    }
}

/// Two objects with equal properties are two values, so replacing one with the
/// other is a change, and writing the same object again is not. A `Core\Time`
/// value is equal by its value.
#[test]
fn an_object_is_compared_by_identity() {
    let source = "<?nvs
final class Address { public string $city = \"rome\"; }
final class Contact implements PropertyChangeObserver {
    public Address $address;
    public Core\\Time\\Duration $wait;
    public function constructor() {
        $this->address = new Address();
        $this->wait = Core\\Time\\Duration::seconds(5);
    }
    public function onPropertyChanged(string $name, mixed $value): void { echo $name, \"/\"; }
}
Contact $c = new Contact();
echo \"|\";
$c->address = $c->address;
$c->wait = Core\\Time\\Duration::seconds(5);
echo \"|\";
$c->address = new Address();
$c->wait = Core\\Time\\Duration::seconds(6);
";
    assert_eq!(output_of(source), "address/wait/||address/wait/");
}

/// The comparisons, branches and virtual calls the script frame of `source`
/// holds.
fn change_work(source: &str) -> usize {
    let program = lower(source);
    let blocks = || {
        program
            .functions
            .iter()
            .filter(|function| &*function.name == nvs_ir::lower::ENTRY_SCRIPT_LABEL)
            .flat_map(|function| &function.blocks)
    };
    let insts = blocks()
        .flat_map(|block| &block.insts)
        .filter(|inst| {
            matches!(
                inst.kind,
                InstKind::BinOp {
                    op: BinOp::Eq | BinOp::NotEq,
                    ..
                } | InstKind::HelperCall {
                    helper: Helper::Identical | Helper::SecretEq | Helper::DecimalEq,
                    ..
                } | InstKind::FieldIsInit { .. }
                    | InstKind::CallVirtual { .. }
            )
        })
        .count();
    let branches = blocks()
        .filter(|block| matches!(block.term, Terminator::Branch { .. }))
        .count();
    insts + branches
}

/// `rule:classes/property-observer-costs-nothing-when-unused`: the same writes
/// to a class that does not implement the interface emit no comparison, no
/// branch and no call. The class that implements it is the control.
#[test]
fn a_class_without_the_interface_emits_no_comparison() {
    let source = |implements: &str| {
        format!(
            "<?nvs
final class Order{implements} {{
    public int $count = 1;
    public string $note = \"a\";
    public ?string $extra = null;
    public function onPropertyChanged(string $name, mixed $value): void {{}}
}}
Order $o = new Order();
$o->count = 2;
$o->note = \"b\";
$o->extra = \"c\";
"
        )
    };
    assert_eq!(change_work(&source("")), 0);
    // One comparison, one branch and one call for each of the three writes.
    assert_eq!(
        change_work(&source(" implements PropertyChangeObserver")),
        9
    );
}

/// An element write compares the element alone, for every way to write one and
/// at every depth, and an equal element calls nothing. `onPropertySet` still
/// runs for each write, and before `onPropertyChanged`.
#[test]
fn an_element_write_of_an_equal_value_calls_nothing() {
    let source = "<?nvs
final class Post implements PropertyObserver, PropertyChangeObserver {
    public array<string> $tags = [\"a\" => \"x\"];
    public array<int> $hits = [\"a\" => 1];
    public array<array<int>> $grid = [\"r\" => [\"c\" => 1]];
    public function onPropertyGet(string $name, mixed $value): void { echo \"get \", $name, \"/\"; }
    public function onPropertySet(string $name, mixed $value): void { echo \"set/\"; }
    public function onPropertyChanged(string $name, mixed $value): void {
        echo $name, \"=\", Core\\Json::encode($value), \"/\";
    }
}
Post $p = new Post();
string $x = \"x\";
$p->tags[\"a\"] = $x . \"\";
$p->tags[\"a\"] = $x . \"y\";
$p->tags[\"a\"] .= \"\";
$p->tags[\"a\"] .= \"z\";
$p->hits[\"a\"] += 0;
$p->hits[\"a\"] += 2;
$p->hits[\"a\"]++;
$p->hits[\"a\"] ??= 9;
$p->grid[\"r\"][\"c\"] = 1;
$p->grid[\"r\"][\"c\"] = 2;
";
    let output = output_of(source);
    // A compound write reads the old element, and only the calls of the writes
    // are under test here.
    let calls: String = output
        .split_inclusive('/')
        .filter(|call| !call.starts_with("get "))
        .collect();
    assert_eq!(
        calls,
        "set/set/tags={\"a\":\"xy\"}/set/set/tags={\"a\":\"xyz\"}/\
         set/set/hits={\"a\":3}/set/hits={\"a\":4}/\
         set/set/grid={\"r\":{\"c\":2}}/"
    );
}

/// Every representation an element may have compares by its own row of
/// `rule:expressions/equality-semantics`: a `decimal` ignores its scale, a
/// `Core\Time` value is equal by value, another object by identity, and `NAN`
/// is never equal. The second write of each pair is the change.
#[test]
fn an_element_is_compared_by_its_own_type() {
    let source = "<?nvs
enum Status { Open, Closed }
final class Tag { public int $n = 1; }
final class Order implements PropertyChangeObserver {
    public array<float> $floats = [1.5];
    public array<bool> $bools = [true];
    public array<decimal> $decimals = [1.10];
    public array<Status> $states = [Status::Open];
    public array<Core\\Time\\Duration> $waits;
    public array<Tag> $objects;
    public array<array<int>> $rows = [[1, 2]];
    public array<?int> $maybe = [1];
    public array<mixed> $any;
    public array<secret string> $tokens = [\"key\"];
    public function constructor() {
        $this->waits = [Core\\Time\\Duration::seconds(5)];
        $this->objects = [new Tag()];
        $this->any = [1];
    }
    public function onPropertyChanged(string $name, mixed $value): void { echo $name, \"/\"; }
}
Order $o = new Order();
echo \"|\";
$o->floats[0] = 1.5;
$o->bools[0] = true;
$o->decimals[0] = 1.1000;
$o->states[0] = Status::Open;
$o->waits[0] = Core\\Time\\Duration::seconds(5);
$o->objects[0] = $o->objects[0];
$o->rows[0] = [1, 2];
$o->maybe[0] = 1;
$o->any[0] = 1;
$o->tokens[0] = \"key\";
echo \"|\";
$o->floats[0] = Core\\Math::NAN;
$o->floats[0] = Core\\Math::NAN;
$o->bools[0] = false;
$o->decimals[0] = 1.2;
$o->states[0] = Status::Closed;
$o->waits[0] = Core\\Time\\Duration::seconds(6);
$o->objects[0] = new Tag();
$o->rows[0] = [2, 1];
$o->maybe[0] = null;
$o->any[0] = \"1\";
$o->tokens[0] = \"other\";
";
    assert_eq!(
        output_of(source),
        "waits/objects/any/||floats/floats/bools/decimals/states/waits/objects/rows/maybe/any/tokens/"
    );
}

/// A key that is not there yet is a change whatever value it gets: a `null`, a
/// zero, an append, a `??=` that writes, and a row the write builds. A `null`
/// over a stored `null` is not.
#[test]
fn an_element_write_with_a_new_key_is_a_change() {
    let source = "<?nvs
final class Post implements PropertyChangeObserver {
    public array<?string> $notes = [];
    public array<int> $hits = [];
    public array<mixed> $any = [];
    public array<array<?int>> $grid = [];
    public function onPropertyChanged(string $name, mixed $value): void {
        echo $name, \"=\", Core\\Json::encode($value), \"/\";
    }
}
Post $p = new Post();
$p->notes[\"a\"] = null;
$p->notes[\"a\"] = null;
$p->any[\"a\"] = null;
$p->any[\"a\"] = null;
$p->hits[\"a\"] = 0;
$p->hits[\"a\"] = 0;
$p->hits[\"b\"] ??= 0;
$p->hits[\"b\"] ??= 1;
$p->hits[] = 0;
echo \"|\";
$p->grid[\"r\"][\"c\"] = null;
$p->grid[\"r\"][\"c\"] = null;
$p->grid[\"r\"][] = null;
$p->grid[][\"c\"] = 1;
";
    assert_eq!(
        output_of(source),
        "notes={\"a\":null}/any={\"a\":null}/hits={\"a\":0}/hits={\"a\":0,\"b\":0}/\
         hits={\"a\":0,\"b\":0,\"0\":0}/|grid={\"r\":{\"c\":null}}/\
         grid={\"r\":{\"c\":null,\"0\":null}}/\
         grid={\"r\":{\"c\":null,\"0\":null},\"0\":{\"c\":1}}/"
    );
}

/// An `unset` is a change only where the key existed, at any depth, and a
/// stored `null` is a key. `onPropertySet` runs for every `unset`.
#[test]
fn an_unset_of_a_missing_key_calls_nothing() {
    let source = "<?nvs
final class Post implements PropertyObserver, PropertyChangeObserver {
    public array<?int> $hits = [\"a\" => 1, \"b\" => null];
    public array<array<int>> $grid = [\"r\" => [\"c\" => 1]];
    public function onPropertyGet(string $name, mixed $value): void { echo \"get/\"; }
    public function onPropertySet(string $name, mixed $value): void { echo \"set/\"; }
    public function onPropertyChanged(string $name, mixed $value): void {
        echo $name, \"=\", Core\\Json::encode($value), \"/\";
    }
}
Post $p = new Post();
unset($p->hits[\"none\"]);
unset($p->hits[\"b\"]);
unset($p->hits[\"b\"]);
unset($p->grid[\"r\"][\"none\"]);
unset($p->grid[\"r\"][\"c\"]);
";
    assert_eq!(
        output_of(source),
        "set/set/hits={\"a\":1}/set/set/set/grid={\"r\":[]}/"
    );
}

/// The steps of an element write keep what they use alive: the guard, the
/// observer that replaces the property, and a receiver with no other owner. The
/// guard writes the property first, so the compare reads what it stored.
#[test]
fn an_element_write_holds_its_receiver_and_compares_after_the_guard() {
    let source = "<?nvs
final class Post implements PropertyGuard, PropertyObserver, PropertyChangeObserver {
    public array<string> $tags = [\"a\" => \"x\"];
    public int $mode = 0;
    public static function make(): Post { return new Post(); }
    public function beforePropertySet(string $name, mixed $value, array<string> $keys): void {
        if ($name == \"tags\" && $this->mode == 1) { $this->mode = 0; $this->tags = [\"a\" => \"new\"]; }
    }
    public function beforePropertyUnset(string $name, array<string> $keys): void {}
    public function onPropertyGet(string $name, mixed $value): void {}
    public function onPropertySet(string $name, mixed $value): void {
        if ($name == \"tags\" && $this->mode == 2) { $this->mode = 0; $this->tags = []; }
    }
    public function onPropertyChanged(string $name, mixed $value): void {
        if ($name == \"tags\") { echo Core\\Json::encode($value), \"/\"; }
    }
}
string $n = \"ne\";
Post::make()->tags[\"b\"] = $n . \"w\";
unset(Post::make()->tags[\"a\"]);
echo \"|\";
Post $p = new Post();
$p->mode = 1;
$p->tags[\"a\"] = $n . \"w\";
echo \"|\";
$p->mode = 2;
$p->tags[\"a\"] = $n . \"xt\";
echo Core\\Arr::count($p->tags);
";
    assert_eq!(
        output_of(source),
        "{\"a\":\"x\",\"b\":\"new\"}/[]/|{\"a\":\"new\"}/|[]/{\"a\":\"next\"}/0"
    );
}

/// Through a union of two classes only the class that implements the interface
/// reports the change.
#[test]
fn an_element_write_through_a_union_reports_in_the_class_that_asked() {
    let source = "<?nvs
final class Plain { public array<int> $hits = [1]; }
final class Told implements PropertyChangeObserver {
    public array<int> $hits = [1];
    public function onPropertyChanged(string $name, mixed $value): void {
        echo $name, \"=\", Core\\Json::encode($value), \"/\";
    }
}
final class Writer {
  public static function write(Plain|Told $o): void {
    $o->hits[0] = 1;
    $o->hits[0] = 2;
    $o->hits[] = 3;
    unset($o->hits[9]);
    unset($o->hits[1]);
    echo Core\\Json::encode($o->hits), \"|\";
  }
}
Writer::write(new Plain());
Writer::write(new Told());
";
    assert_eq!(output_of(source), "[2]|hits=[2]/hits=[2,3]/hits=[2]/[2]|");
}

/// The bytes the run of `source` allocates, with compilation outside the
/// window.
#[cfg(debug_assertions)]
fn bytes_of_run(source: &str) -> usize {
    let unit = compile(source).expect("the fixture compiles");
    let mut ctx = Ctx::buffered();
    unit.install_in(&mut ctx);
    let entry = unit.script().expect("the script frame was compiled");
    let before = nvs_runtime::budget::allocated_bytes();
    entry.call(&mut ctx).expect("the script ran to completion");
    nvs_runtime::budget::allocated_bytes() - before
}

/// An append, a keyed write and an `unset` in a class that implements both
/// observers write the array in place, at one level and in a row. A copy per
/// write allocates with the square of the size, so twice the writes would
/// allocate four times the bytes.
#[cfg(debug_assertions)]
#[test]
fn an_append_in_a_change_observed_class_copies_no_array() {
    let program = |step: &str, n: u32| {
        format!(
            "<?nvs
final class Post implements PropertyObserver, PropertyChangeObserver {{
    public array<int> $hits = [];
    public array<array<int>> $grid = [\"r\" => []];
    public function onPropertyGet(string $name, mixed $value): void {{}}
    public function onPropertySet(string $name, mixed $value): void {{}}
    public function onPropertyChanged(string $name, mixed $value): void {{}}
}}
Post $p = new Post();
$p->hits = Core\\Arr::range(0, {n});
$p->grid[\"r\"] = Core\\Arr::range(0, {n});
var $i = 0;
while ($i < {n}) {{
    {step}
    $i = $i + 1;
}}
echo Core\\Arr::count($p->hits) + Core\\Arr::count($p->grid[\"r\"]);
"
        )
    };
    for step in [
        "$p->hits[] = $i;",
        "$p->hits[$i] = 7;",
        "unset($p->hits[$i]);",
        "$p->grid[\"r\"][] = $i;",
        "$p->grid[\"r\"][$i] = 7;",
        "unset($p->grid[\"r\"][$i]);",
    ] {
        let small = bytes_of_run(&program(step, 2_000));
        let large = bytes_of_run(&program(step, 4_000));
        assert!(
            large < small * 3,
            "`{step}`: 2,000 writes allocated {small} bytes and 4,000 allocated {large}, \
             so a write copies the array"
        );
    }
}

/// A nested `unset` removes its entry where the row is stored, in a variable
/// and in a plain class, at two levels and at three. A row another variable
/// also has is copied once, and that variable keeps every entry. A copy per
/// removal would allocate with the square of the size.
#[cfg(debug_assertions)]
#[test]
fn a_nested_unset_removes_in_place() {
    let program = |setup: &str, target: &str, n: u32| {
        format!(
            "<?nvs
final class Post {{ public array<array<int>> $grid = []; }}
array<int> $items = Core\\Arr::range(0, {n});
{setup}
var $i = 0;
while ($i < {n}) {{
    unset({target}[$i]);
    $i = $i + 1;
}}
echo Core\\Arr::count({target}), \" \", {target}[{n}], \" \", Core\\Arr::count($items);
"
        )
    };
    for (setup, target) in [
        ("array<array<int>> $g = [\"r\" => $items];", "$g[\"r\"]"),
        (
            "array<array<array<int>>> $g = [\"r\" => [\"s\" => $items]];",
            "$g[\"r\"][\"s\"]",
        ),
        (
            "Post $p = new Post(); $p->grid[\"r\"] = $items;",
            "$p->grid[\"r\"]",
        ),
    ] {
        assert_eq!(
            output_of(&program(setup, target, 50)),
            "1 50 51",
            "{target}"
        );
        let small = bytes_of_run(&program(setup, target, 2_000));
        let large = bytes_of_run(&program(setup, target, 4_000));
        assert!(
            large < small * 3,
            "`unset({target}[$i])`: 2,000 removals allocated {small} bytes and 4,000 allocated \
             {large}, so a removal copies the row"
        );
    }
}
