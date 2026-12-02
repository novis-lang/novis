//! A list is on one line or has one item per line, and a line break its author
//! wrote at the list's own level is what breaks it
//! (`rule:tooling/fmt-a-list-is-one-line-or-one-item-per-line`). An item that
//! is a broken chain or ternary breaks the innermost list holding it
//! (`rule:tooling/fmt-a-broken-item-breaks-its-list`).
//!
//! Each case is the smallest file that shows one half of the rule: what counts
//! as a break at the list's own level, what does not, and the one layout a
//! broken list gets. A call's arguments, a parameter list, an array literal,
//! an anonymous object, a shape type's fields and an enum's cases are the lists
//! these cases cover.

use nvs_diagnostics::SourceMap;
use nvs_fmt::format;

/// `source`, formatted, or a panic carrying the refusal if it does not parse.
fn formatted(source: &str) -> String {
    let mut map = SourceMap::new();
    let id = map.add("case.nvs".to_string(), source);
    format(map.file(id)).unwrap_or_else(|refusal| panic!("{refusal}"))
}

/// Asserts `written` formats to `canonical`, and `canonical` to itself.
fn formats_to(written: &str, canonical: &str) {
    assert_eq!(formatted(written), canonical);
    assert_eq!(
        formatted(canonical),
        canonical,
        "formatting is a fixed point"
    );
}

#[test]
fn a_list_on_one_line_stays_on_one_line_however_long() {
    let wide = "<?nvs\nvar $wide = Core\\Arr::sum([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]);\n";
    formats_to(wide, wide);
    let trailing = "<?nvs\nvar $one = Core\\Arr::sum([1, 2, 3,]);\n";
    formats_to(trailing, "<?nvs\nvar $one = Core\\Arr::sum([1, 2, 3]);\n");
}

#[test]
fn a_break_between_two_items_puts_every_item_on_its_own_line() {
    formats_to(
        "<?nvs\n$order = Shop::place($customer,\n    $basket, $address);\n",
        "<?nvs\n$order = Shop::place(\n    $customer,\n    $basket,\n    $address,\n);\n",
    );
}

#[test]
fn a_break_after_the_opener_breaks_the_list() {
    formats_to(
        "<?nvs\nvar $total = Core\\Arr::sum([\n1, 2, 3]);\n",
        "<?nvs\nvar $total = Core\\Arr::sum([\n    1,\n    2,\n    3,\n]);\n",
    );
}

#[test]
fn a_break_before_the_closer_breaks_the_list() {
    formats_to(
        "<?nvs\nvar $total = Core\\Arr::sum([1, 2, 3\n]);\n",
        "<?nvs\nvar $total = Core\\Arr::sum([\n    1,\n    2,\n    3,\n]);\n",
    );
}

#[test]
fn a_break_inside_a_function_body_does_not_break_the_call() {
    let canonical = "\
<?nvs
var $names = Core\\Arr::map($users, fn(User $user): string => {
    return Core\\Str::upper($user->name);
});
";
    formats_to(canonical, canonical);
}

#[test]
fn a_break_inside_a_nested_array_does_not_break_the_outer_list() {
    formats_to(
        "<?nvs\nvar $total = Core\\Arr::sum([1,\n2], 3);\n",
        "<?nvs\nvar $total = Core\\Arr::sum([\n    1,\n    2,\n], 3);\n",
    );
    formats_to(
        "<?nvs\nvar $grid = [[1, 2],\n[3,\n4]];\n",
        "<?nvs\nvar $grid = [\n    [1, 2],\n    [\n        3,\n        4,\n    ],\n];\n",
    );
}

#[test]
fn a_multi_line_item_moves_in_with_its_first_line() {
    formats_to(
        "\
<?nvs
var $names = Core\\Arr::map($users,
fn(User $user): string => {
    return $user->name;
});
",
        "\
<?nvs
var $names = Core\\Arr::map(
    $users,
    fn(User $user): string => {
        return $user->name;
    },
);
",
    );
}

#[test]
fn a_parameter_list_follows_the_list_rule() {
    let one_line = "<?nvs\nclass Shop\n{\n    public function place(Customer $customer, { name: string, count: int } $line, array<int> $basket = [], int $count = 1): int\n    {\n        return $count;\n    }\n}\n";
    formats_to(one_line, one_line);
    formats_to(
        "<?nvs\nclass Shop\n{\n    public function place(Customer $customer,\n        array<int> $basket = [1,\n2]): int\n    {\n        return 1;\n    }\n}\n",
        "<?nvs\nclass Shop\n{\n    public function place(\n        Customer $customer,\n        array<int> $basket = [\n            1,\n            2,\n        ],\n    ): int\n    {\n        return 1;\n    }\n}\n",
    );
    formats_to(
        "<?nvs\nvar $add = fn(int $a,\nint $b): int => $a + $b;\n",
        "<?nvs\nvar $add = fn(\n    int $a,\n    int $b,\n): int => $a + $b;\n",
    );
}

#[test]
fn an_anonymous_object_follows_the_list_rule() {
    formats_to(
        "<?nvs\n$log->write({ level: 'info',\nmessage: 'started' }, true);\n",
        "<?nvs\n$log->write({\n    level: 'info',\n    message: 'started',\n}, true);\n",
    );
    let one_line = "<?nvs\n$log->write({ level: 'info', message: 'started' }, true);\n";
    formats_to(one_line, one_line);
}

#[test]
fn a_shape_types_fields_follow_the_list_rule() {
    formats_to(
        "<?nvs\ntype Line = {name: string,\ncount: int};\n",
        "<?nvs\ntype Line = {\n    name: string,\n    count: int,\n};\n",
    );
    formats_to(
        "<?nvs\ntype Line = {name: string, count: int,};\n",
        "<?nvs\ntype Line = { name: string, count: int };\n",
    );
    // A comma inside a field's own type is not one of the shape's.
    formats_to(
        "<?nvs\nclass Shop\n{\n    public static function total(?{lines: array<{sku: string, count: int}>,\nnote: tainted {text: string}} $order): int\n    {\n        return 0;\n    }\n}\n",
        "<?nvs\nclass Shop\n{\n    public static function total(?{\n        lines: array<{ sku: string, count: int }>,\n        note: tainted { text: string },\n    } $order): int\n    {\n        return 0;\n    }\n}\n",
    );
}

/// An `autoload` line's options bag is one list. On one line it is spaced as
/// an anonymous object is, and a break inside it puts each key on a line of
/// its own. The commas of a list of paths are not the bag's.
#[test]
fn an_autoload_bag_follows_the_list_rule() {
    formats_to(
        "<?nvs\nautoload(['../a', '../b'],{prefix:'App\\Lib' , code:true,});\n",
        "<?nvs\nautoload(['../a', '../b'], { prefix: 'App\\Lib', code: true });\n",
    );
    formats_to(
        "<?nvs\nautoload(['../a', '../b'], {prefix: 'App',\n  code: true, routes: true});\n",
        "<?nvs\nautoload(['../a', '../b'], {\n    prefix: 'App',\n    code: true,\n    routes: true,\n});\n",
    );
}

#[test]
fn an_enum_on_one_line_keeps_its_brace_on_the_enum_line() {
    let canonical = "<?nvs\nenum AxisPosition { Left, Right }\n";
    formats_to("<?nvs\nenum AxisPosition {Left, Right,}\n", canonical);
    formats_to("<?nvs\nenum AxisPosition\n{ Left, Right }\n", canonical);
}

#[test]
fn a_broken_enum_has_an_allman_brace_and_one_case_per_line() {
    formats_to(
        "<?nvs\nenum Permission: uint { Read = 0b001,\nWrite = 0b010 }\n",
        "<?nvs\nenum Permission: uint\n{\n    Read = 0b001,\n    Write = 0b010,\n}\n",
    );
}

#[test]
fn a_line_comment_breaks_the_list_and_stays_with_its_item() {
    let canonical = "\
<?nvs
$order = Shop::place(
    $customer, // who pays
    // what they bought
    $basket,
);
";
    formats_to(
        "<?nvs\n$order = Shop::place($customer, // who pays\n        // what they bought\n  $basket);\n",
        canonical,
    );
}

#[test]
fn a_broken_list_is_a_fixed_point() {
    let canonical = "<?nvs\nvar $steps = [\n    'build',\n\n    'test',\n];\n";
    formats_to("<?nvs\nvar $steps = ['build',\n\n'test'];\n", canonical);
    formats_to(canonical, canonical);
}

#[test]
fn a_broken_concatenation_breaks_the_list_that_holds_it() {
    formats_to(
        "<?nvs\n$page = Document::fromHtml('<p>Invoice</p>'\n. '<p>Total</p>');\n",
        "<?nvs\n$page = Document::fromHtml(\n    '<p>Invoice</p>'\n        . '<p>Total</p>',\n);\n",
    );
}

#[test]
fn only_the_innermost_list_breaks() {
    formats_to(
        "<?nvs\n$reader = Reader::open(Document::fromHtml('<p>Invoice</p>'\n. '<p>Total</p>')->render()->bytes);\n",
        "<?nvs\n$reader = Reader::open(Document::fromHtml(\n    '<p>Invoice</p>'\n        . '<p>Total</p>',\n)->render()->bytes);\n",
    );
}

/// The field's chain is measured from the line the broken object gives the field, so
/// one format reaches the layout a second one keeps.
#[test]
fn a_broken_chain_in_an_object_field_sits_one_level_in_from_the_field() {
    formats_to(
        "<?nvs\nResponse::json({ message: 'To ' . $verb\n    . ' it, confirm on ' . $origin . '.' });\n",
        "<?nvs\nResponse::json({\n    message: 'To ' . $verb\n        . ' it, confirm on ' . $origin . '.',\n});\n",
    );
}

#[test]
fn a_broken_call_chain_breaks_the_list_that_holds_it() {
    formats_to(
        "<?nvs\nReport::send($query->where('state', 'open')\n->fetch(), $mail);\n",
        "<?nvs\nReport::send(\n    $query\n        ->where('state', 'open')\n        ->fetch(),\n    $mail,\n);\n",
    );
}

#[test]
fn a_broken_ternary_breaks_the_list_that_holds_it() {
    formats_to(
        "<?nvs\nLog::write($ok\n? 'done' : 'failed');\n",
        "<?nvs\nLog::write(\n    $ok\n        ? 'done'\n        : 'failed',\n);\n",
    );
}

#[test]
fn a_broken_chain_inside_a_function_body_does_not_break_the_call() {
    let canonical = "\
<?nvs
var $names = Core\\Arr::map($users, fn(User $user): string => {
    return $user->first
        . ' ' . $user->last;
});
";
    formats_to(canonical, canonical);
}
