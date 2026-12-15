//! `rule:programs/classes`' query, run end to end: what reading a query
//! spends, how often its list is built, and what `create()` and `matches`
//! give.
//!
//! Every program below declares its classes in the entry file, which a query
//! lists as it lists a class under a `discoverable` folder.

mod common;

use common::*;

/// Three plugins, one of them with a constructor default, and an argument
/// class `create()` passes to each.
const PLUGINS: &str = "<?nvs
class Db {
    public function constructor(public string $name) {}
}
interface Plugin {
    public function label(): string;
}
class Alpha implements Plugin {
    public function constructor(private Db $db, private int $n = 3) {}
    public function label(): string { return 'alpha:' . $this->db->name . ':' . $this->n; }
}
class Beta implements Plugin {
    public function constructor(private Db $db) {}
    public function label(): string { return 'beta:' . $this->db->name; }
}
abstract class Gamma implements Plugin {}
";

/// Compiles `source`, runs it, and gives how many allocation requests the run
/// made. The unit's constant arrays are built before the window, as a server
/// core builds them when it takes the unit.
///
/// **Only run in a debug build**, for the reason `arrays.rs` gives.
#[cfg(debug_assertions)]
fn allocations_of_run(source: &str) -> usize {
    let unit = compile(source).expect("the fixture compiles");
    let entry = unit.script().expect("the script frame was compiled");
    let mut ctx = Ctx::buffered();
    unit.install_in(&mut ctx);
    let before = nvs_runtime::budget::allocations();
    entry.call(&mut ctx).expect("the script ran to completion");
    nvs_runtime::budget::allocations() - before
}

/// A program that reads a query without `withAttribute` `rounds` times and
/// counts its rows.
#[cfg(debug_assertions)]
fn reads(rounds: i64) -> String {
    format!(
        "{PLUGINS}
var $n = 0;
var $r = 0;
while ($r < {rounds}) {{
    foreach (Core\\Program::classes<Plugin>() as var $class) {{
        $n = $n + 1;
    }}
    $r = $r + 1;
}}
"
    )
}

#[cfg(debug_assertions)]
#[test]
fn a_class_query_allocates_nothing_when_the_program_reads_it() {
    // A difference between two run lengths, so the run's own setup cancels:
    // a row or an array built per read would show as one more allocation per
    // round.
    let short = allocations_of_run(&reads(1));
    let long = allocations_of_run(&reads(50));
    assert_eq!(
        long,
        short,
        "reading a class query 49 more times made {} more allocations",
        long.saturating_sub(short)
    );
}

#[test]
fn a_class_query_is_built_once_per_worker() {
    let source = format!(
        "{PLUGINS}
foreach (Core\\Program::classes<Plugin>() as var $class) {{
    echo $class->name, ' ';
}}
"
    );
    let unit = compile(&source).expect("the fixture compiles");
    let entry = unit.script().expect("the script frame was compiled");
    let mut first = Ctx::buffered();
    let mut second = Ctx::buffered();
    unit.install_in(&mut first);
    unit.install_in(&mut second);
    let (Some(a), Some(b)) = (first.constant_arrays(), second.constant_arrays()) else {
        panic!("a unit with a class query has a set of constant arrays");
    };
    assert!(
        std::rc::Rc::ptr_eq(a, b),
        "two contexts on one core read two sets of the query's rows"
    );
    for ctx in [&mut first, &mut second] {
        entry.call(ctx).expect("the script ran to completion");
        let out = String::from_utf8(ctx.take_buffered_output().expect("a buffered context"))
            .expect("the script echoed UTF-8");
        assert_eq!(out, "Alpha Beta ");
    }
}

#[test]
fn create_builds_each_listed_class_with_the_arguments_of_c() {
    let source = format!(
        "{PLUGINS}
foreach (Core\\Program::classes<Plugin, callable(Db): Plugin>() as var $class) {{
    echo $class->name, '=', $class->create(new Db('main'))->label(), ' ';
}}
"
    );
    assert_eq!(output_of(&source), "Alpha=alpha:main:3 Beta=beta:main ");
}

#[test]
fn a_row_passed_to_a_function_still_creates_its_class() {
    let source = format!(
        "{PLUGINS}
class Factory {{
    public static function make(Core\\Program\\FoundClass<Plugin, callable(Db): Plugin> $row): Plugin {{
        return $row->create(new Db('passed'));
    }}
}}
foreach (Core\\Program::classes<Plugin, callable(Db): Plugin>() as var $class) {{
    echo Factory::make($class)->label(), ' ';
}}
"
    );
    assert_eq!(output_of(&source), "alpha:passed:3 beta:passed ");
}

#[test]
fn matches_gives_each_payload_with_its_member_and_target() {
    let source = "<?nvs
repeatable attribute Tag on class, method, property { label: string }
class Base {
    #[Tag(label: 'base')]
    public function inherited(): void {}
}
#[Tag(label: 'class')]
class Page extends Base {
    #[Tag(label: 'second')]
    public function second(): void {}
    #[Tag(label: 'first')]
    public string $first = '';
}
foreach (Core\\Program::classes<Page>({ withAttribute: Tag::class }) as var $class) {
    echo $class->name, ':';
    foreach ($class->matches as var $match) {
        echo ' ', $match->target, '/', $match->member, '/', $match->attribute->label;
    }
    echo ' new ', $class->create()->first == '' ? 'yes' : 'no';
}
";
    assert_eq!(
        output_of(source),
        "Page: class//class method/second/second property/first/first method/inherited/base new yes"
    );
}
