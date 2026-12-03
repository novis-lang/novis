//! `rule:classes/property-observer`'s property hooks: when each runs, how each is compiled, and a throwing one reaching a `catch`.
//!
//! See `tests/common/mod.rs` for the shared fixtures and for why these go
//! through the real pipeline.

mod common;

use common::*;

/// The whole of `rule:classes/property-hooks`,
/// end to end: a `get` hook produces the value a read yields, a `set` hook
/// commits what a write hands it, the short `=> expr;` form means "return
/// this" for `get` and "store this" for `set`, and inside a hook the property
/// is its own backing slot — which is what lets `$n`'s pair round-trip
/// without recursing.
#[test]
fn a_property_hook_runs_on_every_read_and_write_of_its_property() {
    let source = "<?nvs
class Box {
    public string $label;

    public string $shout {
        get => $this->label . \"!\";
        set(string $v) { $this->label = $v . \"?\"; }
    }

    public int $n {
        get => $this->n + 1;
        set => $value * 2;
    }

    public function constructor(string $label) {
        $this->label = $label;
        $this->n = 5;
    }
}
var $b = new Box(\"hi\");
echo $b->shout, \"/\";
$b->shout = \"yo\";
echo $b->label, \"/\", $b->n, \"/\";
$b->n = 10;
echo $b->n;
";
    assert_eq!(output_of(source), "hi!/yo?/11/21");
}

/// A hooked property is reached through the ordinary `InstKind::Call`, so it
/// is compiled under the same label `nvs_types::signatures::hook_label`
/// spells and needs no dispatch-table entry of its own — the property that
/// keeps a hooked access from costing a new calling convention.
#[test]
fn each_property_hook_is_compiled_under_its_own_label() {
    let unit = compile(
        "<?nvs
class Box {
    public int $n;
    public int $doubled { get => $this->n * 2; }
    public function constructor(int $n) { $this->n = $n; }
}
echo (new Box(2))->doubled;
",
    )
    .expect("the fixture compiles");
    assert!(unit.has_function("Box::$doubled::get"));
    assert!(!unit.has_function("Box::$doubled::set"));
}

/// Every hook a class answers reaches its **runtime descriptor**, keyed by
/// the property and the accessor and inherited the way a method is — which is
/// what lets an access through an erased receiver run the accessor a
/// statically resolved one calls directly, `rule:classes/property-hooks`
/// making every read and write of a hooked property a call to its hook at
/// every access spelling alike.
///
/// Asserted at the descriptor rather than at the label, because
/// `each_property_hook_is_compiled_under_its_own_label` already pins that the
/// function exists: what is new here is the *roster* — an override beating the
/// declaration it overrides, an accessor the subclass did not rewrite still
/// answering from the superclass's body, and a hook staying out of the method
/// table, where a `Class::name()` call and
/// `Core\Reflect\ClassInfo::methods` would otherwise find it.
#[test]
fn a_classs_hooks_reach_its_descriptor_keyed_by_property_and_accessor() {
    let unit = compile(
        "<?nvs
class Base {
    public string $label;
    public string $shout {
        get => $this->label . \"!\";
        set(string $v) { $this->label = $v; }
    }
    public function constructor(string $label) { $this->label = $label; }
}
class Loud extends Base {
    public string $shout {
        set(string $v) { $this->label = $v . \"?\"; }
    }
}
echo (new Loud(\"hi\"))->shout;
",
    )
    .expect("the fixture compiles");

    let base = unit.class_desc("Base").expect("the class is declared");
    for set in [false, true] {
        let row = base
            .hook_row("shout", set)
            .expect("the declaration wrote both accessors");
        assert!(!row.code.is_null(), "set={set}");
    }
    assert!(base.hook_row("label", false).is_none());

    // The subclass rewrote `set` and left `get` alone, so its roster answers
    // one body of its own and one of its parent's — the same precedence
    // `flatten_methods` gives an overridden method, read on the accessor
    // rather than on the name.
    let loud = unit.class_desc("Loud").expect("the class is declared");
    let own = loud.hook_row("shout", true).expect("its own `set`");
    let inherited = loud.hook_row("shout", false).expect("the inherited `get`");
    assert!(!own.code.is_null());
    assert_eq!(
        inherited.code,
        base.hook_row("shout", false)
            .expect("the parent's `get`")
            .code
    );
    assert_ne!(own.code, base.hook_row("shout", true).expect("`set`").code);

    // And neither roster is the method table: a hook is an accessor of a
    // property, so nothing reaching a class by a *method* name finds one.
    assert!(loud.method_row("shout").is_none());
    assert!(loud.method_row("Loud::$shout::set").is_none());
}

/// A hook that throws propagates through
/// `rule:errors/propagation`'s checked-return
/// path like any other call, because it *is* one — the read carries the same
/// error edge a method call does, so the throw reaches an ordinary `catch`
/// rather than escaping the expression that triggered it.
#[test]
fn a_throwing_property_hook_reaches_an_ordinary_catch() {
    let source = "<?nvs
class Guard {
    public int $n;
    public int $checked { get => $this->fail(); }
    public function constructor(int $n) { $this->n = $n; }
    public function fail(): int { throw new LogicError(\"hook said no\"); }
}
var $g = new Guard(1);
try {
    echo $g->checked;
} catch (LogicError $e) {
    echo \"caught: \", $e->message;
}
";
    assert_eq!(output_of(source), "caught: hook said no");
}

/// `rule:types/erased-member-access`'s last clause — hooks behave through an
/// erased receiver exactly as they do anywhere — on the write side, reached by
/// `rule:types/property-key-access`'s `$obj->$key`.
///
/// A key names a **property**, not a slot. A store through one that reached the
/// backing slot would make a class's own `set` advisory for anything holding a
/// key, which is the same hole the reflective write closes and the reason the
/// hook is found on the descriptor rather than lowered against a class the
/// access does not know.
///
/// What is echoed is the *unhooked* property the `set` writes, so the case
/// pins that the hook ran rather than that two spellings of a read agree.
#[test]
fn an_erased_key_write_runs_the_properties_set_hook() {
    let source = "<?nvs
class Box {
    public string $label = \"hi\";

    public string $shout {
        get => $this->label . \"!\";
        set(string $v) { $this->label = $v . \"?\"; }
    }
}

Box $b = new Box();
property<Box> $key = \"shout\" as property<Box>;
$b->$key = \"yo\";
echo $b->label;
";
    assert_eq!(output_of(source), "yo?");
}

/// The same clause on the read side, which the erased access owed for longer:
/// the `get` is found on the descriptor and run with the context the helper is
/// already handed, so a key reads what the class publishes and not the slot
/// behind it.
///
/// The hooked property here is **virtual** — its `get` derives a value from
/// another field and nothing ever writes its slot — so a read that went to
/// storage would not merely answer a stale value but the unwritten-property
/// throw `rule:classes/an-unwritten-property-read-throws` gives.
#[test]
fn an_erased_key_read_runs_the_properties_get_hook() {
    let source = "<?nvs
class Box {
    public string $label = \"hi\";

    public string $shout {
        get => $this->label . \"!\";
        set(string $v) { $this->label = $v . \"?\"; }
    }
}

Box $b = new Box();
property<Box> $key = \"shout\" as property<Box>;
echo $b->$key, \"/\";
$b->label = \"yo\";
echo $b->$key, \"/\", $b->shout;
";
    assert_eq!(output_of(source), "hi!/yo!/yo!");
}

/// An erased or keyed read gives an owned reference on both routes, a slot's
/// value and a `get` hook's return, and its consumer releases it. A second run
/// of every such read leaves no byte on the thread.
#[test]
fn an_erased_read_frees_what_a_get_hook_returned() {
    let source = "<?nvs
class Box {
    public string $label = \"hi\";

    public string $shout {
        get => $this->label . \"!\";
    }
}

Box $b = new Box();
mixed $m = $b;
object $o = $b;
property<Box> $key = \"shout\" as property<Box>;
property<Box> $plain = \"label\" as property<Box>;
echo $m->shout, $o->shout, $b->$key, $m->label, $b->$plain;
string $kept = $b->$key;
echo $kept, $m->shout ?? \"none\";
";
    assert_eq!(output_of(source), "hi!hi!hi!hihihi!hi!");
    let unit = compile(source).expect("the fixture compiles");
    let mut left = 0;
    for _ in 0..2 {
        let before = nvs_runtime::budget::live_bytes();
        let mut ctx = Ctx::buffered();
        unit.install_in(&mut ctx);
        let entry = unit.script().expect("the script frame was compiled");
        entry.call(&mut ctx).expect("the script ran to completion");
        drop(ctx);
        left = nvs_runtime::budget::live_bytes() - before;
    }
    assert_eq!(left, 0, "a second run left {left} bytes");
}
