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
