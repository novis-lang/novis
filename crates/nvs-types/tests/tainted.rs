//! `rule:security/tainted-qualifier`'s `tainted` qualifier — propagation, laundering, and the sinks that refuse it.
//!
//! Moved out of `nvs_types::check`'s inline `mod tests`; every test keeps its
//! own name and body. See `tests/common/mod.rs` for the shared fixtures.

mod common;

use common::*;
use nvs_diagnostics::code;

// `rule:security/taint-propagation` and `rule:security/launderers-are-sink-named`: `tainted` propagation and laundering.

#[test]
fn a_plain_string_is_assignable_into_a_tainted_typed_target() {
    // `rule:security/taint-propagation`: a trusted value is always a safe over-approximation
    // of "may be tainted" — the one-directional widening that rule adds,
    // mirrored from `mixed`'s own one-directional rule.
    let diags = check_in_method(r#"tainted string $t = "literal";"#);
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn a_tainted_value_is_not_assignable_into_a_plain_typed_target() {
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         string $s = $t;\n",
    );
    assert!(diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)));
}

#[test]
fn concatenating_a_tainted_operand_poisons_the_result() {
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         string $s = $t . \"x\";\n",
    );
    assert!(diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)));
}

#[test]
fn interpolating_a_tainted_operand_poisons_the_result() {
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         string $s = \"value: $t\";\n",
    );
    assert!(diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)));
}

#[test]
fn concatenating_two_untainted_operands_stays_untainted() {
    let diags = check_in_method(r#"string $s = "a" . "b";"#);
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn a_checked_conversion_launders_a_tainted_source() {
    // `rule:security/taint-propagation`'s own example: `as uint` already throws on a
    // malformed shape, so a value that survives it is proven safe.
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         uint $n = $t as uint;\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn as_string_does_not_launder_a_tainted_source() {
    // The identity-shaped conversion `rule:security/taint-propagation` must not treat as
    // laundering — otherwise `$tainted as string` would be a silent
    // bypass of the whole mechanism.
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         string $s = $t as string;\n",
    );
    assert!(diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)));
}

// `rule:security/unclassified-parameter-refuses-tainted`: what a registry row's parameter classification does at a call.
// The `Sink` half is pinned by
// `tests/conformance/reject/bytes-pack-and-unpack-refuse-a-tainted-format.nvst`
// over five routes, so what is asserted here is the two marks that *accept*.

#[test]
fn a_neutral_parameter_admits_a_tainted_argument() {
    // `Core\Str::length` answers a `uint`, which carries no byte of its
    // subject — so there is nothing for the qualifier to be carried into and
    // nothing the admission can launder.
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         uint $n = Core\\Str::length($t);\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn a_neutral_parameter_of_a_generic_member_admits_a_tainted_argument() {
    // `Core\Arr::hasKey`'s `array<T>` makes the call generic, and its key is a
    // closed position the first pass checks before any binding. That pass
    // admits the qualifier as the ordinary path does, or a key read back from
    // an array could not be looked up.
    let diags = check_in_method(
        "array<int> $a = [\"x\" => 1];\n\
         tainted string $k = \"x\" as tainted string;\n\
         bool $has = Core\\Arr::hasKey($a, $k);\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn a_neutral_walk_parameter_admits_a_walk_of_tainted_bytes() {
    // `Core\IO::writeStream` writes its chunks and returns nothing, so an array
    // of tainted chunks passes. The element type is still checked.
    let diags = check_in_method(
        "array<tainted bytes> $chunks = [];\n\
         Core\\IO::writeStream(\"b.json\", $chunks);\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
    let diags = check_in_method(
        "array<int> $numbers = [1, 2];\n\
         Core\\IO::writeStream(\"c.json\", $numbers);\n",
    );
    assert!(diags.has_errors(), "an `array<int>` is not a walk of bytes");
}

#[test]
fn a_contagious_parameter_admits_a_tainted_argument_and_taints_the_result() {
    // `Core\Str::join`'s separator decides which bytes come back, so the
    // answer is tainted whenever the separator was.
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         tainted string $s = Core\\Str::join([\"a\", \"b\"], $t);\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn a_contagious_call_does_not_launder_its_argument() {
    // The other half of the same rule, and the half that is a security
    // property rather than a convenience: admitting the argument without
    // carrying the qualifier into the answer would make every `Core` member a
    // laundering hole.
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         string $s = Core\\Str::join([\"a\", \"b\"], $t);\n",
    );
    assert!(diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)));
}

#[test]
fn converting_a_tainted_string_to_bytes_preserves_the_qualifier() {
    // `rule:types/conversion`, amended by `rule:security/taint-propagation`: `bytes`/`string` conversion
    // preserves `tainted` across either direction.
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         tainted bytes $b = $t as bytes;\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn converting_a_tainted_string_to_bytes_does_not_launder_it() {
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         bytes $b = $t as bytes;\n",
    );
    assert!(diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)));
}

#[test]
fn converting_a_written_string_to_markup_is_fine() {
    let diags = check_in_method("Core\\Html\\Markup $m = \"literal\" as Core\\Html\\Markup;\n");
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn converting_a_tainted_string_to_markup_is_diagnosed() {
    let diags = check_in_method(
        "tainted string $t = \"literal\" as tainted string;\n\
         Core\\Html\\Markup $m = $t as Core\\Html\\Markup;\n",
    );
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_MARKUP_NEEDS_WRITTEN_STRING)),
        "{diags:?}"
    );
}

#[test]
fn serialize_decode_refuses_a_tainted_operand() {
    // `rule:classes/serialize-is-a-closed-format`'s last bullet and `rule:security/sink-predicate`: `Core\Serialize::decode`'s
    // parameter is `CoreTy::Blob(Qual::Sink)`, so a payload that came in off
    // the wire is refused where `Core\Json::decode`'s `Text(Qual::Sink)` is —
    // and the danger is not the same one. A JSON decode produces `mixed` a
    // program then has to narrow; this format names *classes* and rebuilds
    // their declared properties, so an attacker-chosen payload picks which
    // class the program is handed. There is no launderer for it: the way in
    // is `Core\Json::decode` plus a checked conversion, not a cast.
    let diags = check_in_method(
        "tainted string $wire = \"payload\" as tainted string;\n\
         mixed $v = Core\\Serialize::decode($wire as bytes);\n",
    );
    assert!(
        diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)),
        "{diags:?}"
    );
}

#[test]
fn serialize_decode_takes_a_plain_operand() {
    // The other side of the bound above: the sink refuses the qualifier, not
    // the type, so bytes the program itself produced cross with nothing
    // written at the call site.
    let diags = check_in_method(
        "bytes $b = Core\\Serialize::encode(1);\n\
         mixed $v = Core\\Serialize::decode($b);\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn converting_a_runtime_computed_untainted_string_to_markup_is_still_diagnosed() {
    // `rule:core-classes/html-auto-escape`: only a literal token qualifies — even an untainted
    // runtime value is refused.
    let diags = check_in_method(
        "string $s = \"literal\";\n\
         Core\\Html\\Markup $m = $s as Core\\Html\\Markup;\n",
    );
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_MARKUP_NEEDS_WRITTEN_STRING)),
        "{diags:?}"
    );
}

/// The help line of the one `E0417` `body` reports.
fn markup_help(body: &str) -> String {
    let diags = check_in_method(body);
    let found = diags
        .iter()
        .find(|d| d.code == Some(code::E_MARKUP_NEEDS_WRITTEN_STRING))
        .unwrap_or_else(|| panic!("no E0417: {diags:?}"));
    found
        .notes
        .iter()
        .find(|n| n.starts_with("help: "))
        .cloned()
        .unwrap_or_else(|| panic!("E0417 has no help: {found:?}"))
}

#[test]
fn markup_conversion_help_follows_what_the_operand_can_hold() {
    // The refusal is the same for every operand; the help is the repair that
    // fits it. An operand that can hold a `Markup` object needs an `is` test,
    // one that is a `Markup` needs no conversion, and only a string is told to
    // build or escape the markup.
    let mixed = markup_help(
        "mixed $v = 1;\n\
         Core\\Html\\Markup $m = $v as Core\\Html\\Markup;\n",
    );
    assert!(mixed.contains("is Core\\Html\\Markup"), "{mixed}");
    let nullable = markup_help(
        "?Core\\Html\\Markup $v = null;\n\
         Core\\Html\\Markup $m = $v as Core\\Html\\Markup;\n",
    );
    assert!(nullable.contains("is Core\\Html\\Markup"), "{nullable}");
    let same = markup_help(
        "Core\\Html\\Markup $v = \"<b>x</b>\" as Core\\Html\\Markup;\n\
         Core\\Html\\Markup $m = $v as Core\\Html\\Markup;\n",
    );
    assert!(same.contains("Remove `as Core\\Html\\Markup`"), "{same}");
    let text = markup_help(
        "string $s = \"literal\";\n\
         Core\\Html\\Markup $m = $s as Core\\Html\\Markup;\n",
    );
    assert!(text.contains("strings written in the code"), "{text}");
    assert!(text.contains("Core\\Html::fromSource"), "{text}");
}

// `rule:security/launderer-answers-a-carrier`: the escaped value is a carrier, and the two halves of that which
// cannot be read off a registry row. `Core\Html::escape`'s return type is a
// signature and `nvs-stdlib` asserts it; these are claims about the *language*
// — what `.` admits and what `as` converts — and only this crate can make them.

#[test]
fn markup_is_not_stringable_and_has_no_concat_row() {
    // `rule:core-classes/html-escape-answers-markup`: `tainted string $line = "Hello " . $m;` is refused. The
    // claim is not about the assignment's qualifier — it is that `.` has no
    // row for the carrier at all, so the refusal stands whatever the target
    // type is. `.` otherwise admits a `Stringable` object, which is exactly why
    // this needs asserting: a carrier that grew a `toString` would start
    // concatenating silently, and the eager-escape bug `rule:security/launderer-answers-a-carrier` removes would
    // be back with `.` spelling it instead of `escape`.
    let diags = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         string $line = \"Hello \" . $m;\n",
    );
    assert!(
        diags.has_errors(),
        "`.` has no row for a carrier: {diags:?}"
    );

    // The other side of the same bound, so a rule that refused every operand
    // of `.` fails here: `+` *does* have a row for two carriers, and it
    // produces the carrier back. That is `rule:core-classes/html-auto-escape`'s composition, and
    // `rule:core-classes/html-escape-answers-markup` leans on it — the correction it offers the
    // reader is to write `+` where they wrote `.`, so `+` has to work.
    let diags = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         Core\\Html\\Markup $both = (\"Hello \" as Core\\Html\\Markup) + $m;\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");

    // And `+` refuses the mixed pair rather than escaping the plain half. An
    // operator that escaped silently would be the surprise `rule:security/launderer-answers-a-carrier` removes.
    let diags = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         Core\\Html\\Markup $bad = $m + \"x\";\n",
    );
    assert!(
        diags.has_errors(),
        "`+` composes two carriers and lifts neither: {diags:?}"
    );
}

#[test]
fn markup_does_not_convert_to_string() {
    // `rule:core-classes/html-to-source`: there is no `Markup as string`, because one would reopen
    // the hole in a keystroke — `Core\Html::escape($x) as string . $tainted` is
    // the *Context* bug with an extra word in it. `Core\Html::toSource` is the
    // only way out and it is a member, so it is greppable and carries a written
    // reason at the site.
    let diags = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         string $s = $m as string;\n",
    );
    assert!(
        diags.has_errors(),
        "`Markup as string` is not a conversion: {diags:?}"
    );

    // Nor by assignment, which is the same claim without the operator: the
    // carrier is a class type and a `string` target does not admit one.
    let diags = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         string $s = $m;\n",
    );
    assert!(
        diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)),
        "{diags:?}"
    );

    // The exit that does exist, asserted alongside so that a rule closing the
    // conversion by closing the type fails here. `toSource` answers a plain
    // `string` — not a `tainted` one, since the bytes were already laundered.
    let diags = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         string $s = Core\\Html::toSource($m, \"the one way out\");\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn a_computed_to_source_reason_is_refused_at_the_call() {
    // `rule:core-classes/html-to-source`'s second sentence, which `nvs_types::reasons` owns: the
    // reason is what makes this hatch safe, so a computed one is refused where
    // it is written rather than left to a run time that would accept any
    // string at all.
    let computed = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         string $why = \"cached fragment\";\n\
         string $s = Core\\Html::toSource($m, $why);\n",
    );
    assert!(
        computed
            .iter()
            .any(|d| d.code == Some(code::E_REASON_NOT_WRITTEN_DIRECTLY)),
        "{computed:?}"
    );

    // Concatenation is the same refusal and the interesting half of it: half
    // the text is in the source, and a reason that is *partly* written is one
    // nobody wrote.
    let joined = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         string $who = \"the cache\";\n\
         string $s = Core\\Html::toSource($m, \"stored by \" . $who);\n",
    );
    assert!(
        joined
            .iter()
            .any(|d| d.code == Some(code::E_REASON_NOT_WRITTEN_DIRECTLY)),
        "{joined:?}"
    );

    // A written text needs a letter or digit to be a reason. Spaces alone are
    // refused under the same code, and one letter in any script is enough.
    let empty = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         string $s = Core\\Html::toSource($m, \"   \");\n",
    );
    assert!(
        empty
            .iter()
            .any(|d| d.code == Some(code::E_REASON_NOT_WRITTEN_DIRECTLY)),
        "{empty:?}"
    );
    let one_letter = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         string $s = Core\\Html::toSource($m, \" é \");\n",
    );
    assert!(!one_letter.has_errors(), "{one_letter:?}");

    // A `name:` argument is read at the parameter it fills, wherever it was
    // written — `rule:core-api/parameters-are-callable-by-name`, through the
    // argument mapping `nvs_types::expr::args` hands this pass.
    let named = check_in_method(
        "Core\\Html\\Markup $m = \"<b>\" as Core\\Html\\Markup;\n\
         string $why = \"cached fragment\";\n\
         string $s = Core\\Html::toSource(reason: $why, markup: $m);\n",
    );
    assert!(
        named
            .iter()
            .any(|d| d.code == Some(code::E_REASON_NOT_WRITTEN_DIRECTLY)),
        "{named:?}"
    );
}

#[test]
fn a_const_reason_is_written_in_the_code_and_compiles() {
    // The refusal above is "not in the source", not "not a string literal
    // token". A `const` folds, so the justification is still greppable and
    // still readable at the site — which is the shape a long reason wants, and
    // `Core\Secret::reveal`'s own position on the same question
    // (`nvs_stdlib::html`'s module doc).
    let diags = check_src(
        "<?nvs
class Fragments {
    const string WHY = \"the cache stores rendered bytes, not the guarantee\";

    public function store(Core\\Html\\Markup $m): string
    {
        return Core\\Html::toSource($m, Fragments::WHY);
    }
}
",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

// `rule:security/tainted-qualifier`: `tainted {…}` over a shape, which the parser
// distributes to every text-carrying field and then erases.

#[test]
fn tainted_over_a_shape_taints_every_text_field() {
    // The qualifier reached `a`, so a tainted value fits it. Without the
    // distribution the field would be a plain `string` and this would be the
    // mismatch `a_tainted_value_is_not_assignable_into_a_plain_typed_target`
    // pins one storage kind along.
    let diags = check_in_method(
        "tainted {a: string, n: int} $s = {a: \"literal\" as tainted string, n: 1};\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn a_tainted_shape_is_not_assignable_to_the_same_shape_unqualified() {
    // The distribution is what makes this fall out of rules that already stand:
    // the qualified shape's fields are `tainted string`, the unqualified one's
    // are `string`, and shape assignability is field-by-field ordinary
    // assignability (`rule:types/shape-type`) over an axis that only widens one
    // way (`a_tainted_value_is_not_assignable_into_a_plain_typed_target`). So a
    // shape is no laundering route, and no rule of its own says so.
    let diags = check_in_method(
        "tainted {a: string} $t = {a: \"literal\" as tainted string};\n\
         ({a: string}) $plain = $t;\n",
    );
    assert!(
        diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)),
        "{diags:?}"
    );
}

#[test]
fn a_field_read_off_a_tainted_shape_is_tainted() {
    let diags = check_in_method(
        "tainted {a: string} $s = {a: \"literal\" as tainted string};\n\
         string $bad = $s->a;\n",
    );
    assert!(
        diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)),
        "{diags:?}"
    );
}

#[test]
fn tainted_reaches_through_an_array_element_and_a_nested_shape() {
    // The two spellings are one type, so each is assignable into the other.
    // Asserting it in both directions is what makes this the distribution
    // rather than one-directional widening.
    let diags = check_src(
        "<?nvs
type Qualified = tainted {rows: array<string>, inner: {b: string}};
type Spelled = {rows: array<tainted string>, inner: {b: tainted string}};
class T {
    public function m(Qualified $a, Spelled $b): void
    {
        $b = $a;
        $a = $b;
    }
}
",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn a_tainted_shape_naming_no_text_field_is_refused() {
    // A qualifier that promises nothing still reads as a promise, so the empty
    // distribution is a diagnostic rather than a no-op. Written in a parameter,
    // because a local's type is trial-parsed and any diagnostic raised inside
    // one backtracks the whole statement (`crates/nvs-syntax/src/parser/stmt.rs:956`).
    let diags = check_src_allowing_parse_errors(
        "<?nvs
class T {
    public function m(tainted {n: int} $p): void {}
}
",
    );
    assert!(
        diags
            .iter()
            .any(|d| d.code == Some(code::E_TAINTED_SHAPE_HAS_NO_TEXT)),
        "{diags:?}"
    );
}

// `rule:security/taint-propagation`: text out of `mixed` is `tainted`.

#[test]
fn every_way_text_leaves_mixed_answers_the_tainted_form() {
    let diags = check_in_method(
        "mixed $m = 1;\n\
         tainted string $a = $m as string;\n\
         ?tainted string $b = $m as ?string;\n\
         tainted bytes $c = $m as bytes;\n\
         array<tainted string> $d = $m as array<string>;\n\
         secret tainted string $e = $m as secret string;\n\
         tainted string $f = \"x\" . $m;\n\
         tainted string $g = \"x $m\";\n\
         int $h = $m as int;\n\
         bool $i = $m as bool;\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn text_out_of_mixed_is_not_assignable_into_a_plain_string() {
    for line in [
        "string $s = $m as string;",
        "string $s = \"x\" . $m;",
        "string $s = \"x $m\";",
        "?string $s = $m as ?string;",
        "array<string> $s = $m as array<string>;",
    ] {
        let diags = check_in_method(&format!("mixed $m = 1;\n{line}\n"));
        assert!(
            diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)),
            "{line}: {diags:?}"
        );
    }
}

#[test]
fn a_conversion_keeps_tainted_through_a_nullable_and_an_array() {
    for line in [
        "?tainted string $t = null;\nstring $s = $t as string;",
        "array<tainted string> $t = [];\narray<string> $s = $t as array<string>;",
    ] {
        let diags = check_in_method(line);
        assert!(
            diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)),
            "{line}: {diags:?}"
        );
    }
}

#[test]
fn a_shape_or_binding_receiving_text_out_of_mixed_must_be_written_tainted() {
    for (line, refused) in [
        ("$p = ($m as {n: string})->n;", true),
        ("$p = ($m as tainted {n: string})->n;", false),
        ("$p = ($m as {n: int})->n;", false),
        ("if ($m is {n: string}) {}", true),
        ("if ($m is tainted {n: string}) {}", false),
    ] {
        let diags = check_in_method(&format!("mixed $m = 1;\n{line}\n"));
        let got = diags
            .iter()
            .any(|d| d.code == Some(code::E_UNCHECKED_TEXT_NOT_TAINTED));
        assert_eq!(got, refused, "{line}: {diags:?}");
    }
}

#[test]
fn a_foreach_key_from_outside_the_program_must_be_written_tainted() {
    for (line, refused) in [
        (
            "foreach (($m as array<mixed>) as string $k => mixed $v) {}",
            true,
        ),
        ("foreach ($am as string $k => mixed $v) {}", true),
        ("foreach ($ts as string $k => tainted string $v) {}", true),
        (
            "foreach ($ts as tainted string $k => tainted string $v) {}",
            false,
        ),
        ("foreach ($ints as string $k => int $v) {}", false),
        ("foreach ($ints as tainted string $k => int $v) {}", false),
    ] {
        let diags = check_in_method(&format!(
            "mixed $m = 1;\narray<mixed> $am = [];\narray<tainted string> $ts = [];\n\
             array<int> $ints = [];\n{line}\n"
        ));
        let got = diags
            .iter()
            .any(|d| d.code == Some(code::E_UNCHECKED_TEXT_NOT_TAINTED));
        assert_eq!(got, refused, "{line}: {diags:?}");
    }
}

#[test]
fn a_var_key_over_outside_keys_is_tainted_and_over_the_programs_own_is_not() {
    for (subject, refused) in [
        ("array<tainted string> $a = [];", true),
        ("array<int> $a = [];", false),
    ] {
        let diags = check_in_method(&format!(
            "{subject}\nforeach ($a as var $k => var $v) {{\n    string $plain = $k;\n}}\n"
        ));
        let got = diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH));
        assert_eq!(got, refused, "{subject}: {diags:?}");
    }
}

#[test]
fn a_shape_filled_from_an_objects_mixed_or_tainted_field_must_be_written_tainted() {
    for (line, refused) in [
        ("$p = ($this->loose as {n: string})->n;", true),
        ("$p = ($this as {loose: string})->loose;", true),
        ("$p = ($this as {held: string})->held;", true),
        ("$p = ($this as {missing: string})->missing;", true),
        ("$p = ($this as tainted {loose: string})->loose;", false),
        ("$p = ($this as {plain: string})->plain;", false),
        ("$p = ($this as {loose: int})->loose;", false),
        ("if ($this is {loose: string}) {}", true),
        ("if ($this is tainted {held: string}) {}", false),
    ] {
        let diags = check_src(&format!(
            "<?nvs\nclass T {{\n  public mixed $loose = 1;\n  public tainted string $held = \"\";\n  \
             public string $plain = \"\";\n  function m(): void {{\n{line}\n  }}\n}}\n"
        ));
        let got = diags
            .iter()
            .any(|d| d.code == Some(code::E_UNCHECKED_TEXT_NOT_TAINTED));
        assert_eq!(got, refused, "{line}: {diags:?}");
    }
}

#[test]
fn a_nullable_or_union_operand_with_no_array_member_does_not_convert_to_an_array() {
    for (line, refused) in [
        ("?string $s = null;\n$a = $s as array<string>;", true),
        ("?string $s = null;\n$a = $s as ?array<string>;", true),
        ("string|int $s = 1;\n$a = $s as array<string>;", true),
        ("?array<int> $s = null;\n$a = $s as array<string>;", false),
        ("mixed $s = null;\n$a = $s as array<string>;", false),
    ] {
        let diags = check_in_method(line);
        let got = diags.iter().any(|d| d.code == Some(code::E_NO_CONVERSION));
        assert_eq!(got, refused, "{line}: {diags:?}");
    }
}

// `Core\Str::join`'s parts are contagious on the array's element: every
// entry's bytes are in the answer, so a tainted entry is admitted and taints
// the result.

#[test]
fn join_over_tainted_parts_compiles_and_answers_a_tainted_string() {
    let diags = check_in_method(
        "mixed $m = [\"a\"];\n\
         array<tainted string> $parts = $m as array<string>;\n\
         tainted string $s = Core\\Str::join($parts, \", \");\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn join_over_tainted_parts_does_not_launder_them() {
    let diags = check_in_method(
        "mixed $m = [\"a\"];\n\
         array<tainted string> $parts = $m as array<string>;\n\
         string $s = Core\\Str::join($parts, \", \");\n",
    );
    assert!(
        diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)),
        "{diags:?}"
    );
}

#[test]
fn join_over_plain_parts_and_a_plain_separator_answers_a_plain_string() {
    let diags = check_in_method(
        "array<string> $parts = [\"a\", \"b\"];\n\
         string $s = Core\\Str::join($parts, \", \");\n",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

// `Core\Csv::format`'s rows are contagious on the inner element, as `join`'s
// parts are: every field's bytes are in the document.

#[test]
fn csv_format_over_tainted_fields_answers_a_tainted_string_and_does_not_launder_them() {
    let rows = "tainted string $t = \"a\" as tainted string;\n\
                array<array<tainted string>> $rows = [[$t, \"b\"]];\n";
    let tainted = check_in_method(&format!(
        "{rows}tainted string $s = Core\\Csv::format($rows, {{header: [\"x\", \"y\"]}});\n"
    ));
    assert!(!tainted.has_errors(), "{tainted:?}");
    let plain = check_in_method(&format!("{rows}string $s = Core\\Csv::format($rows);\n"));
    assert!(
        plain.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)),
        "{plain:?}"
    );
    let untouched = check_in_method(
        "array<array<string>> $rows = [[\"a\"]];\n\
         string $s = Core\\Csv::format($rows);\n",
    );
    assert!(!untouched.has_errors(), "{untouched:?}");
}

#[test]
fn an_encoded_value_carries_the_outside_text_it_contains() {
    // `rule:security/taint-propagation`: `Core\Json::encode` writes every
    // string the value holds into its result, and JSON escaping leaves a `'`
    // where it was, so the result is
    // `tainted` whenever the value carries outside text anywhere.
    let diags = check_src(
        "<?nvs
class Leaf {
    public tainted string $name = \"\";
}
class Clean {
    public int $n = 0;
}
class P {
    public static function sink(string $s): void {}

    public static function a(tainted string $t): void { P::sink(Core\\Json::encode($t)); }
    public static function b(array<tainted string> $t): void { P::sink(Core\\Json::encode($t)); }
    public static function c(mixed $m): void { P::sink(Core\\Json::encode($m)); }
    public static function d(?tainted string $t): void { P::sink(Core\\Json::encode($t)); }
    public static function e({name: tainted string} $s): void { P::sink(Core\\Json::encode($s)); }
    public static function f(Leaf $l): void { P::sink(Core\\Json::encode($l)); }
    public static function g(tainted string $t): void { P::sink(Core\\Json::encode([\"q\" => $t])); }

}
",
    );
    let mismatches = diags
        .iter()
        .filter(|d| d.code == Some(code::E_TYPE_MISMATCH))
        .count();
    assert_eq!(mismatches, 7, "{diags:?}");
}

#[test]
fn an_encoded_value_with_no_outside_text_is_plain() {
    let diags = check_src(
        "<?nvs
class Clean {
    public int $n = 0;
    public string $label = \"\";
}
class P {
    public static function sink(string $s): void {}
    public static function a(array<int> $n): void { P::sink(Core\\Json::encode($n)); }
    public static function b({n: int, label: string} $s): void { P::sink(Core\\Json::encode($s)); }
    public static function c(Clean $c): void { P::sink(Core\\Json::encode($c)); }
    public static function d(string $s): void { P::sink(Core\\Json::encode([\"a\" => 1, \"b\" => $s])); }
}
",
    );
    assert!(!diags.has_errors(), "{diags:?}");
}

#[test]
fn encode_each_pieces_carry_what_encode_text_carries() {
    // `Core\Json::encodeEach` is `encode` one item at a time, so a piece is
    // `tainted bytes` exactly where `encode`'s text of the same items is
    // `tainted string`. A walk is judged by the element its `foreach` gives.
    let tainted = check_src(
        "<?nvs
class Leaf {
    public tainted string $name = \"\";
}
class P {
    public static function sink(bytes $b): void {}
    public static function walk(): Iterator<tainted string> { yield \"x\" as tainted string; }

    public static function a(array<tainted string> $t): void { foreach (Core\\Json::encodeEach($t) as var $p) { P::sink($p); } }
    public static function b(array<mixed> $m): void { foreach (Core\\Json::encodeEach($m) as var $p) { P::sink($p); } }
    public static function c(array<{name: tainted string}> $s): void { foreach (Core\\Json::encodeEach($s) as var $p) { P::sink($p); } }
    public static function d(array<Leaf> $l): void { foreach (Core\\Json::encodeEach($l) as var $p) { P::sink($p); } }
    public static function e(): void { foreach (Core\\Json::encodeEach(P::walk()) as var $p) { P::sink($p); } }
}
",
    );
    let mismatches = tainted
        .iter()
        .filter(|d| d.code == Some(code::E_TYPE_MISMATCH))
        .count();
    assert_eq!(mismatches, 5, "{tainted:?}");
    let plain = check_src(
        "<?nvs
class Clean {
    public int $n = 0;
    public string $label = \"\";
}
class P {
    public static function sink(bytes $b): void {}
    public static function walk(): Iterator<int> { yield 1; }

    public static function a(array<int> $n): void { foreach (Core\\Json::encodeEach($n) as bytes $p) { P::sink($p); } }
    public static function b(array<{n: int, label: string}> $s): void { foreach (Core\\Json::encodeEach($s, { lines: true }) as bytes $p) { P::sink($p); } }
    public static function c(array<Clean> $c): void { foreach (Core\\Json::encodeEach($c) as bytes $p) { P::sink($p); } }
    public static function d(): void { foreach (Core\\Json::encodeEach(P::walk()) as bytes $p) { P::sink($p); } }
}
",
    );
    assert!(!plain.has_errors(), "{plain:?}");
}

#[test]
fn a_response_stream_writes_encode_each_pieces() {
    // A stream's `write` is a sink, so it takes the pieces of items that hold
    // no outside text, and refuses the pieces of items that do.
    let plain = check_in_method(
        "array<{ id: int, name: string }> $users = [{ id: 1, name: \"Ada\" }];\n\
         var $out = Core\\Response::startStream(\"application/json\");\n\
         foreach (Core\\Json::encodeEach($users) as bytes $piece) {\n\
             $out->write($piece);\n\
         }\n",
    );
    assert!(!plain.has_errors(), "{plain:?}");
    let tainted = check_in_method(
        "array<tainted string> $names = [\"Ada\" as tainted string];\n\
         var $out = Core\\Response::startStream(\"application/json\");\n\
         foreach (Core\\Json::encodeEach($names) as var $piece) {\n\
             $out->write($piece);\n\
         }\n",
    );
    assert!(
        tainted.has_errors(),
        "a tainted piece is not a chunk a stream writes"
    );
}

#[test]
fn join_still_refuses_secret_parts() {
    let diags = check_in_method(
        "secret string $token = \"literal\";\n\
         array<secret string> $parts = [$token];\n\
         string $s = Core\\Str::join($parts, \", \");\n",
    );
    assert!(
        diags.iter().any(|d| d.code == Some(code::E_TYPE_MISMATCH)),
        "{diags:?}"
    );
}
