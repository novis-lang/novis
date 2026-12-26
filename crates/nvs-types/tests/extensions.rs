//! A loaded extension's class in the checker: `rule:packaging/extension-calls-are-statically-typed`.
//!
//! Every test but one reads the conformance fixture `Shop\Ledger`'s manifest, the one the `.nvst`
//! cases load, so the checker is held to the same declarations the runtime is. The one is
//! `rule:security/extension-contagion` over a shape result, which no `Ledger` method returns from
//! a `string`, and its manifest is written beside it ([`outline`]).

use std::sync::Arc;

use nvs_diagnostics::{Diagnostics, SourceMap, code};
use nvs_ext::manifest::Manifest;
use nvs_hir::{QName, resolve_file_with_extensions};
use nvs_stdlib::registry::Qual;
use nvs_syntax::parse_file;
use nvs_types::check::check_program_loaded;
use nvs_types::expr_table::ExprTypeTable;
use nvs_types::signatures::SignatureTable;
use nvs_types::ty::{Ty, TypeInterner};

/// The fixture's manifest.
fn ledger() -> Manifest {
    let path = nvs_repo::path("tests/conformance/ext/fixtures/ledger/manifest.json");
    let bytes = std::fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    Manifest::parse(&bytes).expect("the fixture's manifest reads")
}

/// Checks `body` inside a method, with `set` as the loaded extension set.
fn check(body: &str, set: &[Manifest]) -> Diagnostics {
    let set: Vec<_> = set.iter().cloned().map(Arc::new).collect();
    let set = set.as_slice();
    let src = format!("<?nvs\nclass T {{\n  function m(): void {{\n{body}\n  }}\n}}\n");
    let mut map = SourceMap::new();
    let file = map.add("t.nvs", &src);
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(file), &mut diags);
    assert!(!diags.has_errors(), "the snippet parses: {diags:?}");
    let classes = nvs_types::ext_lib::hir_classes(set);
    let module = resolve_file_with_extensions(&stmts, map.file(file), &classes, &mut diags);
    if diags.has_errors() {
        return diags;
    }
    check_program_loaded(
        &[nvs_types::ProgramFile {
            src: map.file(file),
            stmts: &stmts,
        }],
        &module,
        None,
        nvs_types::Backtracking::Allow,
        &nvs_types::Grants::default(),
        None,
        set,
        &mut TypeInterner::new(),
        &mut ExprTypeTable::new(),
        &mut diags,
    );
    diags
}

/// The signature table of `set` alone.
fn table(set: &[Manifest]) -> (SignatureTable, TypeInterner) {
    let mut interner = TypeInterner::new();
    let set: Vec<_> = set.iter().cloned().map(Arc::new).collect();
    let table = nvs_types::ext_lib::signatures(&set, &mut interner);
    (table, interner)
}

fn codes(diags: &Diagnostics) -> Vec<&'static str> {
    diags
        .iter()
        .filter_map(|diag| diag.code.map(|code| code.as_str()))
        .collect()
}

#[test]
fn a_loaded_manifest_class_is_in_the_signature_table() {
    let (table, mut interner) = table(&[ledger()]);
    let class = table
        .get(&QName::parse("Shop\\Ledger"))
        .expect("the loaded class is in the table");
    let echo = &class.methods["echoInt"];
    assert!(echo.is_static, "an extension method is static");
    assert_eq!(echo.params.to_vec(), vec![interner.int()]);
    assert_eq!(echo.param_names.to_vec(), vec!["number".to_owned()]);
    assert_eq!(echo.return_ty, interner.int());
    let optional = &class.methods["echoOptional"];
    assert_eq!(
        optional.required(),
        0,
        "a manifest default makes the parameter optional"
    );
    assert_eq!(class.methods["writeLine"].return_ty, interner.void());
    let fetch = class.methods["fetch"].return_ty;
    assert_eq!(
        interner.get(fetch),
        &Ty::TaintedString,
        "a source's result is tainted"
    );
    let calls = check(
        "int $n = Shop\\Ledger::echoInt(7);\n\
         string $s = Shop\\Ledger::echoString(\"seven\");\n\
         ?int $o = Shop\\Ledger::echoOptional();\n\
         array<int> $l = Shop\\Ledger::echoList([1, 2]);\n\
         Shop\\Ledger::writeLine(\"a line\");",
        &[ledger()],
    );
    assert!(!calls.has_errors(), "well-typed calls compile: {calls:?}");
}

#[test]
fn an_extension_method_parameter_carries_its_manifest_qualifier_where_core_puts_one() {
    let (table, _) = table(&[ledger()]);
    let class = table.get(&QName::parse("Shop\\Ledger")).expect("loaded");
    assert_eq!(class.methods["writeLine"].qual_at(0), Some(Qual::Sink));
    assert_eq!(
        class.methods["echoString"].qual_at(0),
        Some(Qual::Contagious)
    );
    assert_eq!(class.methods["fail"].qual_at(1), Some(Qual::Contagious));
}

#[test]
fn an_extension_call_with_a_wrong_argument_type_does_not_compile() {
    let diags = check("int $n = Shop\\Ledger::echoInt(\"seven\");", &[ledger()]);
    assert!(
        diags.has_errors(),
        "a string for an `int` parameter compiles"
    );
    let core = check("int $n = Core\\Str::length(7);", &[]);
    assert_eq!(
        codes(&diags),
        codes(&core),
        "the wrong argument gives the code a `Core` call gives"
    );
    let arity = check("int $n = Shop\\Ledger::echoInt();", &[ledger()]);
    assert!(arity.has_errors(), "a missing required argument compiles");
}

#[test]
fn a_tainted_argument_to_an_extension_sink_is_refused_with_the_code_a_core_sink_gives() {
    let sink = check(
        "tainted string $t = \"a\";\nShop\\Ledger::writeLine($t);",
        &[ledger()],
    );
    assert!(sink.has_errors(), "a tainted argument reaches a sink");
    let core = check("tainted string $t = \"a\";\nCore\\IO::remove($t);", &[]);
    assert_eq!(
        codes(&sink),
        codes(&core),
        "the extension sink gives the code a `Core` sink gives"
    );
    let source = check(
        "Shop\\Ledger::writeLine(Shop\\Ledger::fetch());",
        &[ledger()],
    );
    assert_eq!(codes(&source), codes(&core), "a source's result is tainted");
    let carried = check(
        "tainted string $t = \"a\";\nShop\\Ledger::writeLine(Shop\\Ledger::echoString($t));",
        &[ledger()],
    );
    assert_eq!(
        codes(&carried),
        codes(&core),
        "a result is tainted when its argument was"
    );
    let plain = check(
        "Shop\\Ledger::writeLine(Shop\\Ledger::echoString(\"a\"));",
        &[ledger()],
    );
    assert!(
        !plain.has_errors(),
        "a plain argument stays plain: {plain:?}"
    );
}

#[test]
fn an_extension_that_requests_any_io_is_a_source_whatever_its_methods_declare() {
    let core = check("tainted string $t = \"a\";\nCore\\IO::remove($t);", &[]);
    for kind in ["read", "write", "connect"] {
        let mut reaching = ledger();
        let wants = vec!["data/".to_owned()];
        match kind {
            "read" => reaching.requests.read = wants,
            "write" => reaching.requests.write = wants,
            _ => reaching.requests.connect = wants,
        }
        let echoed = check(
            "Shop\\Ledger::writeLine(Shop\\Ledger::echoString(\"a\"));",
            &[reaching],
        );
        assert_eq!(
            codes(&echoed),
            codes(&core),
            "a `{kind}` request makes every text result tainted"
        );
    }
}

#[test]
fn a_secret_argument_to_an_extension_is_refused_with_the_code_a_core_boundary_gives() {
    let core = check(
        "secret string $s = \"a\";\nuint $n = Core\\Str::length($s);",
        &[],
    );
    assert!(
        core.has_errors(),
        "a secret argument reaches `Core\\Str::length`"
    );
    for call in [
        "string $r = Shop\\Ledger::echoString($s);",
        "Shop\\Ledger::writeLine($s);",
    ] {
        let diags = check(&format!("secret string $s = \"a\";\n{call}"), &[ledger()]);
        assert_eq!(
            codes(&diags),
            codes(&core),
            "`{call}` gives the code a `Core` boundary gives"
        );
    }
}

/// A call through a method reference is not read as a call of the extension, so
/// `reject_secret_extension_argument` never sees it. The types of the
/// reference refuse the value instead, also at a `mixed` parameter.
#[test]
fn a_secret_through_a_reference_to_an_extension_method_does_not_compile() {
    let json = br#"{
      "manifest": 1, "world": "1.0.0", "class": "Shop\\Notes", "interface": "shop:notes/api",
      "methods": [
        {"name": "text", "params": [{"name": "value", "type": "string"}],
         "returns": "int", "help": "Reads a text."},
        {"name": "any", "params": [{"name": "value", "type": "mixed"}],
         "returns": "int", "help": "Reads a value."},
        {"name": "list", "params": [{"name": "values", "type": "array<mixed>"}],
         "returns": "int", "help": "Reads a list."}
      ]
    }"#;
    let notes = Manifest::parse(json).expect("the manifest reads");
    let set = [notes];
    for (method, plain, secret) in [
        ("text", "\"a\"", "$s"),
        ("any", "\"a\"", "$s"),
        ("any", "[\"a\"]", "$list"),
        ("any", "{k: \"a\"}", "{k: $s}"),
        ("list", "[\"a\"]", "[$s]"),
        ("list", "[\"a\"]", "$list"),
    ] {
        for kind in ["var", "callable"] {
            let program = |value: &str| {
                format!(
                    "secret string $s = \"a\";\narray<secret string> $list = [$s];\n\
                     {kind} $f = Shop\\Notes::{method};\n$f({value});"
                )
            };
            if kind == "var" {
                let admitted = check(&program(plain), &set);
                assert!(
                    !admitted.has_errors(),
                    "`{method}({plain})` does not compile: {admitted:?}"
                );
            }
            assert!(
                check(&program(secret), &set).has_errors(),
                "`{method}({secret})` through a `{kind}` compiles"
            );
        }
    }
}

#[test]
fn an_extension_class_constant_has_its_manifest_type() {
    let (table, mut interner) = table(&[ledger()]);
    let class = table.get(&QName::parse("Shop\\Ledger")).expect("loaded");
    assert_eq!(class.constants["CURRENCY"].ty, interner.string());
    let read = check("string $c = Shop\\Ledger::CURRENCY;", &[ledger()]);
    assert!(
        !read.has_errors(),
        "the constant reads as a string: {read:?}"
    );
    let wrong = check("int $c = Shop\\Ledger::CURRENCY;", &[ledger()]);
    assert!(wrong.has_errors(), "a string constant assigns to an `int`");
}

#[test]
fn an_extension_enum_is_an_enum_in_the_extension_namespace() {
    let (table, interner) = table(&[ledger()]);
    let class = table.get(&QName::parse("Shop\\Ledger")).expect("loaded");
    let echo = &class.methods["echoUnit"];
    assert!(
        matches!(interner.get(echo.return_ty), Ty::Enum(name, _) if name.to_string() == "Shop\\Unit"),
        "`Unit` is the enum `Shop\\Unit`: {:?}",
        interner.get(echo.return_ty)
    );
    let read = check(
        "Shop\\Unit $u = Shop\\Ledger::echoUnit(Shop\\Unit::Kilogram);",
        &[ledger()],
    );
    assert!(
        !read.has_errors(),
        "a case crosses and comes back: {read:?}"
    );
    let unknown = check("Shop\\Unit $u = Shop\\Unit::Pound;", &[ledger()]);
    assert!(
        unknown.has_errors(),
        "a case the manifest does not declare compiles"
    );
    let number = check("Shop\\Unit $u = Shop\\Ledger::echoUnit(1);", &[ledger()]);
    assert!(number.has_errors(), "an `int` passes as a `Shop\\Unit`");
}

#[test]
fn an_extension_resource_is_a_class_in_the_extension_namespace() {
    let (table, interner) = table(&[ledger()]);
    let class = table.get(&QName::parse("Shop\\Ledger")).expect("loaded");
    let open = &class.methods["openRoute"];
    assert!(
        matches!(interner.get(open.return_ty), Ty::Class(name, _) if name.to_string() == "Shop\\Route"),
        "`Route` is the class `Shop\\Route`: {:?}",
        interner.get(open.return_ty)
    );
    let passed = check(
        "Shop\\Route $r = Shop\\Ledger::openRoute(3);\nint $n = Shop\\Ledger::routeStop($r);",
        &[ledger()],
    );
    assert!(
        !passed.has_errors(),
        "a resource written in type position is not declared: {passed:?}"
    );
    let number = check("int $n = Shop\\Ledger::routeStop(3);", &[ledger()]);
    assert!(number.has_errors(), "an `int` passes as a `Shop\\Route`");
    let made = check("Shop\\Route $r = new Shop\\Route();", &[ledger()]);
    assert!(made.has_errors(), "a program makes a resource with `new`");
}

#[test]
fn an_extension_class_is_unknown_when_the_set_does_not_load_it() {
    let diags = check("int $n = Shop\\Ledger::echoInt(7);", &[]);
    assert!(
        codes(&diags).contains(&code::E_UNDEFINED_CLASS.as_str()),
        "a class no extension of the set declares is undeclared: {diags:?}"
    );
}

/// A manifest whose methods take a `string` and return shapes, which `Shop\Ledger` has none of:
/// `headings` returns a list of records with text in them, and `levels` one with none.
fn outline() -> Manifest {
    let json = br#"{
      "manifest": 1, "world": "1.0.0", "class": "Shop\\Outline", "interface": "shop:outline/api",
      "methods": [
        {"name": "headings", "params": [{"name": "text", "type": "string"}],
         "returns": "array<{level: int, text: string}>", "help": "The headings of `text`."},
        {"name": "levels", "params": [{"name": "text", "type": "string"}],
         "returns": "array<{level: int}>", "help": "The heading levels of `text`."}
      ]
    }"#;
    Manifest::parse(json).expect("the manifest reads")
}

#[test]
fn a_tainted_argument_taints_every_string_in_an_extension_shape_result() {
    let admitted = check(
        "tainted string $t = \"# a\";\n\
         array<{level: int, text: tainted string}> $h = Shop\\Outline::headings($t);",
        &[outline()],
    );
    assert!(
        !admitted.has_errors(),
        "a tainted argument is admitted where the result's shape has text: {admitted:?}"
    );
    let laundered = check(
        "tainted string $t = \"# a\";\n\
         array<{level: int, text: string}> $h = Shop\\Outline::headings($t);",
        &[outline()],
    );
    assert!(
        laundered.has_errors(),
        "the text field of the result is tainted, so it is not a plain `string`"
    );
    let plain = check(
        "array<{level: int, text: string}> $h = Shop\\Outline::headings(\"# a\");",
        &[outline()],
    );
    assert!(
        !plain.has_errors(),
        "a plain argument gives a plain result: {plain:?}"
    );
    let textless = check(
        "tainted string $t = \"# a\";\narray<{level: int}> $l = Shop\\Outline::levels($t);",
        &[outline()],
    );
    assert!(
        textless.has_errors(),
        "a result with no text has nowhere to carry `tainted`, so the argument is refused"
    );
}

/// A manifest whose method takes its input inside a shape, as the image component's plan does.
fn thumbs() -> Manifest {
    let json = br#"{
      "manifest": 1, "world": "1.0.0", "class": "Shop\\Thumbs", "interface": "shop:thumbs/api",
      "methods": [
        {"name": "render", "params": [{"name": "plan", "type": "{source: bytes, width: int}"}],
         "returns": "bytes", "help": "A smaller copy of `source`."}
      ]
    }"#;
    Manifest::parse(json).expect("the manifest reads")
}

#[test]
fn a_tainted_field_of_a_shape_argument_taints_an_extension_result() {
    let laundered = check(
        "tainted bytes $t = \"a\" as bytes;\n\
         var $p = {source: $t, width: 4};\n\
         bytes $out = Shop\\Thumbs::render($p);",
        &[thumbs()],
    );
    assert!(
        laundered.has_errors(),
        "a tainted field of the plan makes the result tainted, so it is not plain `bytes`"
    );
    let admitted = check(
        "tainted bytes $t = \"a\" as bytes;\n\
         var $p = {source: $t, width: 4};\n\
         tainted bytes $out = Shop\\Thumbs::render($p);",
        &[thumbs()],
    );
    assert!(
        !admitted.has_errors(),
        "the plan's tainted field is admitted, and the result is tainted: {admitted:?}"
    );
    let plain = check(
        "var $p = {source: \"a\" as bytes, width: 4};\n\
         bytes $out = Shop\\Thumbs::render($p);",
        &[thumbs()],
    );
    assert!(
        !plain.has_errors(),
        "a plan with no outside text gives a plain result: {plain:?}"
    );
}

/// A `Core\Uri` in a result has no `tainted` form, so the result cannot carry the argument's mark
/// even where it has a `string` beside the URI (`rule:security/extension-contagion`).
#[test]
fn a_tainted_argument_is_refused_where_the_result_has_a_uri_beside_its_text() {
    let manifest = Manifest::parse(
        br#"{
            "manifest": 1, "world": "1.0.0", "class": "Shop\\Links", "interface": "shop:links/api",
            "methods": [{"name": "read", "params": [{"name": "text", "type": "string"}],
                         "returns": "{link: Core\\Uri, name: string}"}]
        }"#,
    )
    .expect("the manifest reads");
    let set = std::slice::from_ref(&manifest);
    let call = |ty: &str| {
        check(
            &format!(
                "{ty} $in = \"https://example.com/\";\n\
                 string $out = Shop\\Links::read($in)->link->toString();"
            ),
            set,
        )
    };
    assert_eq!(codes(&call("string")), Vec::<&str>::new());
    assert_eq!(codes(&call("tainted string")), ["E0401"]);
}
