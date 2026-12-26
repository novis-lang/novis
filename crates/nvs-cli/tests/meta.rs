//! `nvs meta --json`, driven as a consumer drives it —
//! `rule:core-api/reference-card`'s
//! *Verification* section: a golden of `rule:tooling/meta-json`'s shape over the first documented
//! member, through the built binary for the same reason `openapi.rs` goes
//! through it — the contract is what the *command* prints.

use std::process::Command;

/// `nvs meta <args...>`, as `(stdout, success)`.
fn meta(args: &[&str]) -> (String, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("meta")
        .args(args)
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    (
        String::from_utf8(out.stdout).expect("the document is UTF-8"),
        out.status.success(),
    )
}

/// The parsed document, and the one member of it `class::member` names.
fn member(document: &serde_json::Value, class: &str, member: &str) -> serde_json::Value {
    document["classes"]
        .as_array()
        .expect("`classes` is an array")
        .iter()
        .find(|c| c["name"] == class)
        .unwrap_or_else(|| panic!("{class} is in the document"))["members"]
        .as_array()
        .expect("`members` is an array")
        .iter()
        .find(|m| m["name"] == member)
        .unwrap_or_else(|| panic!("{class}::{member} is in the document"))
        .clone()
}

/// The parsed document's top-level enum `name` names.
fn core_enum(document: &serde_json::Value, name: &str) -> serde_json::Value {
    document["enums"]
        .as_array()
        .expect("`enums` is an array")
        .iter()
        .find(|e| e["name"] == name)
        .unwrap_or_else(|| panic!("{name} is in the document"))
        .clone()
}

/// The parsed document's constant `class::name` names.
fn constant(document: &serde_json::Value, class: &str, name: &str) -> serde_json::Value {
    document["classes"]
        .as_array()
        .expect("`classes` is an array")
        .iter()
        .find(|c| c["name"] == class)
        .unwrap_or_else(|| panic!("{class} is in the document"))["constants"]
        .as_array()
        .expect("`constants` is an array")
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("{class}::{name} is in the document"))
        .clone()
}

/// The `rule:tooling/meta-json` golden: `Core\Str::length`, the simple case — the `$name` its one
/// parameter is callable by, a `short`, one documented parameter, a `return`,
/// and no `errors` or `shape` key because neither is written.
#[test]
fn the_golden_for_str_length_matches_the_contract() {
    let (doc, ok) = meta(&["--json"]);
    assert!(ok, "`nvs meta --json` succeeds");
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");
    assert_eq!(
        member(&document, r"Core\Str", "length"),
        serde_json::json!({
            "name": "length",
            "kind": "static",
            "names": ["s"],
            "signature": "length(string $s): uint",
            "params": [ { "name": "s", "type": "string", "qualifier": "neutral" } ],
            "returns": "uint",
            "doc": {
                "short": "Counts the graphemes in `$s`. A grapheme is what a person counts as \
                          one character, so a letter with a combining accent counts once. Every \
                          `Core\\Str` function counts in graphemes. The result is never a byte \
                          count.",
                "params": [ { "name": "s", "desc": "The string to measure." } ],
                "return": "The number of graphemes. The empty string gives `0`."
            }
        })
    );
}

/// Every member the document lists carries a `doc` with a `short` — the
/// registry's own guard `every_registry_row_carries_a_reference_card` seen
/// from the consumer's side, so a card the emitter dropped on the way out
/// would show here. `names` is beside it on every row, because `rule:core-api/shape-rules` R2's
/// by-name surface is signature and not documentation. The omission rule
/// itself — no key for a field with nothing written — is proven over
/// synthetic cards in `meta.rs`'s own tests, because every shipped row
/// carries a card.
#[test]
fn every_member_carries_a_doc_key() {
    let (doc, _) = meta(&["--json"]);
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");
    let mut undocumented = Vec::new();
    for class in document["classes"]
        .as_array()
        .expect("`classes` is an array")
    {
        for m in class["members"].as_array().expect("`members` is an array") {
            // `names` is absent, not empty, on a member with no parameter —
            // the omission rule again — so it is not a thing to require here.
            let written = m["doc"]["short"].as_str().is_some_and(|s| !s.is_empty());
            if !written {
                undocumented.push(format!("{}::{}", class["name"], m["name"]));
            }
        }
    }
    assert!(
        undocumented.is_empty(),
        "members without a card: {undocumented:?}"
    );
}

/// The other members documented as proof: an options bag is one `params`
/// entry per option under the option's own name, and a thrown error is an
/// `errors` entry naming the class a `catch` writes.
#[test]
fn the_options_and_errors_of_the_proof_members_are_emitted() {
    let (doc, _) = meta(&["--json"]);
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");

    let encode = member(&document, r"Core\Json", "encode");
    let names: Vec<&str> = encode["doc"]["params"]
        .as_array()
        .expect("params")
        .iter()
        .map(|p| p["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["value", "pretty", "escapeUnicode"]);
    assert_eq!(encode["doc"]["errors"][0]["error"], "LogicError");

    let matched = member(&document, r"Core\Regex", "match");
    let errors = matched["doc"]["errors"].as_array().expect("errors");
    assert_eq!(
        errors.len(),
        1,
        "one entry per class thrown, its conditions in the desc"
    );
    assert_eq!(errors[0]["error"], "RuntimeError");
}

/// The `rule:tooling/meta-json` enum golden: `Core\Arr::Order`, top-level beside `classes`, a `short` and
/// one `cases` entry per case in declaration order.
#[test]
fn the_golden_for_order_matches_the_contract() {
    let (doc, _) = meta(&["--json"]);
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");
    assert_eq!(
        core_enum(&document, r"Core\Arr::Order"),
        serde_json::json!({
            "name": r"Core\Arr::Order",
            "doc": {
                "short": "The direction `Core\\Arr::sort` and `sortByKey` put elements in. It is \
                          the `{ order: … }` option, and it is `Asc` when you leave it out.",
                "cases": [
                    { "name": "Asc", "desc": "Smallest first. This is the default when `{ order: … }` is left out." },
                    { "name": "Desc", "desc": "Largest first." }
                ]
            }
        })
    );
}

/// The `rule:tooling/meta-json` constant golden: `Core\Math::PI`, under its class's `constants`, its
/// one-sentence card as `doc`.
#[test]
fn the_golden_for_math_pi_matches_the_contract() {
    let (doc, _) = meta(&["--json"]);
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");
    assert_eq!(
        constant(&document, r"Core\Math", "PI"),
        serde_json::json!({
            "name": "PI",
            "type": "float",
            "value": "3.141592653589793",
            "doc": "The ratio of a circle's circumference to its diameter, `3.14159…` as the \
                    nearest `float`."
        })
    );
}

/// Every enum and every constant carries its card too — the same guard, on
/// the rosters a member's card points at. `Core\Arr::SetOn` and `Core\Math::TAU` are
/// named outright beside the walk, so one entry of each roster is asserted
/// directly and a roster that emptied would fail here rather than pass over
/// nothing.
#[test]
fn every_enum_and_constant_carries_a_doc_key() {
    let (doc, _) = meta(&["--json"]);
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");
    assert!(core_enum(&document, r"Core\Arr::SetOn")["doc"]["short"].is_string());
    assert!(constant(&document, r"Core\Math", "TAU")["doc"].is_string());
    let mut undocumented = Vec::new();
    for declared in document["enums"].as_array().expect("`enums` is an array") {
        if !declared["doc"]["short"].is_string() {
            undocumented.push(declared["name"].to_string());
        }
    }
    for class in document["classes"]
        .as_array()
        .expect("`classes` is an array")
    {
        // A class with no constants has no `constants` key at all.
        let Some(constants) = class["constants"].as_array() else {
            continue;
        };
        for c in constants {
            if !c["doc"].is_string() {
                undocumented.push(format!("{}::{}", class["name"], c["name"]));
            }
        }
    }
    assert!(
        undocumented.is_empty(),
        "enums and constants without a card: {undocumented:?}"
    );
}

/// The built-in image component's classes follow the registry's in `classes`:
/// `Novis\Image\Image` and `Novis\Image\Color` from its Novis source with their
/// public members only, and `Novis\Image\Codec` from its manifest with every
/// export `static` and its unions under `types`. Its enums follow the
/// registry's in `enums`, under the export class's namespace, with their cases.
// covers: tools:cli/nvs-meta-json
#[test]
fn meta_lists_the_built_in_components_classes_and_enums() {
    let (doc, ok) = meta(&["--json"]);
    assert!(ok, "`nvs meta --json` succeeds");
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");
    let names = |class: &str| -> Vec<String> {
        document["classes"]
            .as_array()
            .expect("`classes` is an array")
            .iter()
            .find(|c| c["name"] == class)
            .unwrap_or_else(|| panic!("{class} is in the document"))["members"]
            .as_array()
            .expect("`members` is an array")
            .iter()
            .map(|m| m["name"].as_str().expect("a member has a name").to_owned())
            .collect()
    };
    let image = names(r"Novis\Image\Image");
    for public in [
        "open",
        "create",
        "fromRaw",
        "resized",
        "encode",
        "encodeVariants",
        "raw",
    ] {
        assert!(
            image.contains(&public.to_owned()),
            "Image::{public} is listed"
        );
    }
    for private in ["constructor", "then", "lastFormat", "rgba"] {
        assert!(
            !image.contains(&private.to_owned()),
            "Image::{private} is private and not listed"
        );
    }
    // The private constructor's public promoted properties are read by a
    // program, so they are listed, after the constructor's place.
    assert_eq!(
        names(r"Novis\Image\Color"),
        ["$r", "$g", "$b", "$alpha", "rgba", "hex"]
    );
    assert_eq!(
        names(r"Novis\Image\Codec"),
        [
            "info",
            "run",
            "variants",
            "compare",
            "hash",
            "placeholder",
            "palette",
            "qr",
            "barcode"
        ]
    );
    assert_eq!(
        member(&document, r"Novis\Image\Codec", "info")["kind"],
        "static"
    );
    let signature = member(&document, r"Novis\Image\Codec", "info")["signature"].clone();
    assert!(
        signature
            .as_str()
            .is_some_and(|s| s.starts_with(r"info(Core\Bytes::Source $data): { format: Format")),
        "{signature}"
    );
    assert_eq!(
        member(&document, r"Novis\Image\Image", "resized")["kind"],
        "instance"
    );
    let fit = core_enum(&document, r"Novis\Image\Image::Fit");
    assert_eq!(fit["cases"][0]["name"], "Cover");
    core_enum(&document, r"Novis\Image\Format");
    for name in ["Gravity", "Filter", "Axis", "Blend"] {
        core_enum(&document, &format!(r"Novis\Image\Image::{name}"));
    }
    core_enum(&document, r"Novis\Image\QrCode::Level");
    let codec = document["classes"]
        .as_array()
        .expect("`classes` is an array")
        .iter()
        .find(|c| c["name"] == r"Novis\Image\Codec")
        .expect("Codec is in the document");
    let source = codec["types"]
        .as_array()
        .expect("the export class lists its manifest's unions under `types`")
        .iter()
        .find(|t| t["name"] == r"Novis\Image\Codec::Source")
        .expect("the union `Source` is listed under the export class");
    assert!(
        source["type"].as_str().is_some_and(|t| t.contains(" | ")),
        "a union's type is its cases' shapes joined by `|`: {source}"
    );
    assert_eq!(
        names(r"Novis\Spreadsheet\Engine"),
        [
            "writerOpen",
            "writerStyle",
            "writerSheet",
            "writerRows",
            "writerPart",
            "writerDefine",
            "writerCell",
            "writerColumn",
            "writerFinish",
            "readerOpen",
            "readerSheets",
            "readerMacros",
            "readerMerged",
            "readerLinks",
            "readerNotes",
            "readerNames",
            "readerTables",
            "readerImages",
            "readerProperties",
            "readerEvaluate",
            "readerHeader",
            "readerRows",
            "templateOpen",
            "templateSet",
            "templateFill",
            "templateItems",
            "templateFinish"
        ]
    );
    names(r"Novis\Spreadsheet\Written");
    names(r"Novis\Spreadsheet\Row");
    assert_eq!(
        names(r"Novis\Spreadsheet\Reader"),
        [
            "open",
            "sheets",
            "macros",
            "merged",
            "links",
            "notes",
            "names",
            "tables",
            "evaluate",
            "images",
            "properties",
            "rows"
        ]
    );
    assert_eq!(
        names(r"Novis\Spreadsheet\Workbook"),
        [
            "createForDownload",
            "createForFile",
            "createForStream",
            "createInMemory",
            "fromRows",
            "addSheet",
            "defineName",
            "finish"
        ]
    );
    assert_eq!(
        names(r"Novis\Spreadsheet\Sheet"),
        [
            "constructor",
            "addRow",
            "addRows",
            "cell",
            "column",
            "mergeCells",
            "addLink",
            "addNote",
            "addValidation",
            "addOutlineGroup",
            "addTable",
            "addConditionalFormat",
            "addImage",
            "addChart",
            "setPrintOptions",
            "protect"
        ]
    );
    assert_eq!(
        names(r"Novis\Spreadsheet\Chart"),
        [
            "constructor",
            "$kind",
            "$series",
            "$combined",
            "$title",
            "$xTitle",
            "$yTitle",
            "$legend",
            "$labels",
            "column",
            "bar",
            "line",
            "area",
            "pie",
            "doughnut",
            "scatter",
            "withSeries",
            "combinedWith"
        ]
    );
    assert_eq!(
        names(r"Novis\Spreadsheet\Formula"),
        ["constructor", "$text", "$cached", "of"]
    );
    assert_eq!(
        names(r"Novis\Spreadsheet\Cell"),
        ["constructor", "$value", "$style", "$runs", "of", "rich"]
    );
    assert_eq!(
        names(r"Novis\Spreadsheet\Export"),
        ["constructor", "download", "save", "to", "bytes"]
    );
    assert_eq!(
        names(r"Novis\Spreadsheet\Style"),
        ["constructor", "$fields", "$key", "of"]
    );
    assert_eq!(
        names(r"Novis\Spreadsheet\Template"),
        ["open", "set", "fill"]
    );
    for name in [
        r"Style::Line",
        r"Style::Underline",
        r"Style::Align",
        r"Style::Valign",
        r"Reader::Visibility",
        r"Reader::SheetKind",
        r"Sheet::RuleKind",
        r"Sheet::Operator",
        r"Sheet::Orientation",
        r"Chart::Kind",
        r"CellError",
    ] {
        core_enum(&document, &format!(r"Novis\Spreadsheet\{name}"));
    }
}

/// A built-in member's card is its source's `///` run or its manifest's
/// `help`, under `doc.short` as a `Core` member's is, and an enum's card is
/// its manifest `help`. A class's card is its source's `///` run, or for the
/// export class its manifest's class `help`. `every_member_carries_a_doc_key` above then holds every
/// built-in member to a card too, because it walks the same `classes`.
// covers: tools:cli/nvs-meta-json
#[test]
fn a_built_in_member_carries_its_card() {
    let (doc, _) = meta(&["--json"]);
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");
    let short = |value: serde_json::Value| value["doc"]["short"].as_str().map(str::to_owned);
    let open = short(member(&document, r"Novis\Image\Image", "open")).expect("open has a card");
    assert!(
        open.starts_with("`Image::open` starts from an encoded image"),
        "{open}"
    );
    assert!(
        !open.contains("///"),
        "the marker is not part of the card: {open}"
    );
    assert_eq!(
        short(member(&document, r"Novis\Image\Codec", "info")).as_deref(),
        Some(
            "Reads the format, the size and the orientation of an encoded image from its header. No pixel is decoded."
        )
    );
    assert!(short(core_enum(&document, r"Novis\Image\Image::Fit")).is_some());
    let class = |name: &str| {
        document["classes"]
            .as_array()
            .expect("`classes` is an array")
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("{name} is in the document"))
            .clone()
    };
    assert!(
        short(class(r"Novis\Image\Image")).is_some(),
        "the class carries its own card"
    );
    assert!(
        short(class(r"Novis\Image\Codec"))
            .is_some_and(|card| card.starts_with("The functions that decode")),
        "the export class carries its manifest's `help` as its card"
    );
}

/// `--json` is required: a `meta` that prints nothing would be a subcommand
/// that succeeds having done nothing, exactly as `build` without `--openapi`.
// covers: tools:cli/nvs-meta-json
#[test]
fn meta_without_json_is_refused() {
    let (_, ok) = meta(&[]);
    assert!(!ok);
}

/// The fixture program `rule:tooling/meta-json-takes-a-program`'s tests read,
/// as a path this binary can be handed from any working directory.
///
/// Built from `CARGO_MANIFEST_DIR` because the fixture's own `@example` paths
/// resolve against the file that wrote them, so the entry point has to be the
/// committed file rather than a copy somewhere else.
fn fixture() -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/meta/program.nvs")
        .display()
        .to_string()
}

/// `program`, the one key an entry point adds.
fn program(args: &[&str]) -> serde_json::Value {
    let (doc, ok) = meta(args);
    assert!(ok, "`nvs meta {args:?}` succeeds");
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");
    document["program"].clone()
}

/// The declaration `roster::name` names in the program half.
fn declared(program: &serde_json::Value, roster: &str, name: &str) -> serde_json::Value {
    program[roster]
        .as_array()
        .unwrap_or_else(|| panic!("`{roster}` is an array"))
        .iter()
        .find(|d| d["name"] == name)
        .unwrap_or_else(|| panic!("{name} is in `{roster}`"))
        .clone()
}

/// The seam `rule:tooling/meta-json-takes-a-program` states: the argument adds
/// one key and changes nothing else, so the two renderers already on this
/// pipeline — `bun nv reference` and the website's Core reference — read the
/// same bytes they did before it existed.
///
/// Asserted by taking the program half back out of the entry-point document and
/// comparing what is left, byte for byte, against the no-argument one. A
/// document that had been reshaped anywhere — a key renamed, a roster moved
/// under the program, a field emitted only when a program is named — fails here
/// while both halves still look right read on their own.
// covers: tools:cli/nvs-meta-json
#[test]
fn meta_json_with_no_argument_is_byte_identical_to_the_registry_dump() {
    let (registry, ok) = meta(&["--json"]);
    assert!(ok, "`nvs meta --json` succeeds");
    let (with_program, ok) = meta(&["--json", &fixture()]);
    assert!(ok, "`nvs meta --json <entry>` succeeds");

    let mut document: serde_json::Value =
        serde_json::from_str(&with_program).expect("the document is JSON");
    let removed = document
        .as_object_mut()
        .expect("the document is an object")
        .remove("program");
    assert!(removed.is_some(), "an entry point adds a `program` key");
    assert_eq!(format!("{document}\n"), registry);
}

/// An entry point's own declarations reach the document, in every roster the
/// program fills and in the shape the registry half already uses: a class with
/// `members` and `constants`, an enum with `cases`, and a `type` alias with the
/// type it stands for.
// covers: tools:cli/nvs-meta-json
#[test]
fn meta_json_with_an_entry_emits_the_programs_declarations() {
    let program = program(&["--json", &fixture()]);

    let greeter = declared(&program, "classes", "Greeter");
    let members: Vec<(&str, &str)> = greeter["members"]
        .as_array()
        .expect("`members` is an array")
        .iter()
        .map(|m| {
            (
                m["name"].as_str().expect("a name"),
                m["kind"].as_str().expect("a kind"),
            )
        })
        .collect();
    assert_eq!(
        members,
        vec![
            ("$last", "property"),
            ("constructor", "constructor"),
            ("greet", "instance"),
            ("anyone", "static"),
        ]
    );
    assert_eq!(
        declared(&greeter, "constants", "OPENING"),
        serde_json::json!({
            "name": "OPENING",
            "visibility": "public",
            "type": "string",
            "value": "'Hello'",
            "doc": { "short": "The word every greeting opens with." },
        })
    );
    assert_eq!(
        greeter["members"][2]["signature"],
        "greet(string $who): string"
    );

    let volume = declared(&program, "enums", "Volume");
    assert_eq!(volume["backing"], "int");
    let cases: Vec<&str> = volume["cases"]
        .as_array()
        .expect("`cases` is an array")
        .iter()
        .map(|c| c["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(cases, vec!["Quiet", "Normal"]);

    assert_eq!(declared(&program, "types", "Greeting")["type"], "string");
}

/// An alias a body owns is emitted inside its owner's entry, under the same
/// `types` key and in the same card shape the file-scope form already has —
/// named `Owner::Name`, which is the spelling a program reaches it by
/// (`rule:types/type-alias`).
///
/// A class and an enum both own one here, because the member is one rule for
/// every body that has a class-shaped name. What the two rosters must not do is
/// merge: the owner's aliases are its own and the file-scope roster holds only
/// what was written at file scope, so a consumer asking "what does this program
/// declare" gets each name exactly once.
#[test]
fn meta_json_nests_a_class_scoped_alias_under_its_owner() {
    let program = program(&["--json", &fixture()]);

    let greeter = declared(&program, "classes", "Greeter");
    assert_eq!(
        declared(&greeter, "types", "Greeter::Card"),
        serde_json::json!({
            "name": "Greeter::Card",
            "type": "{ text: string, volume: int }",
            "doc": { "short": "What a rendered greeting is: its text and how loudly to say it." },
        })
    );
    // An alias is not a member: it declares no value, takes no visibility and is
    // gone by runtime, so it never joins the roster a property and a method
    // share.
    let names: Vec<&str> = greeter["members"]
        .as_array()
        .expect("`members` is an array")
        .iter()
        .map(|m| m["name"].as_str().expect("a name"))
        .collect();
    assert!(!names.contains(&"Card"), "an alias is not in `members`");

    // The enum's is undocumented, so it carries no `doc` key — the registry's
    // omission rule, which the second declaration site inherits whole.
    assert_eq!(
        declared(
            &declared(&program, "enums", "Volume"),
            "types",
            "Volume::Pair"
        ),
        serde_json::json!({ "name": "Volume::Pair", "type": "array<Volume>" })
    );

    // And the file-scope roster is still only what file scope declared.
    let file_scope: Vec<&str> = program["types"]
        .as_array()
        .expect("`types` is an array")
        .iter()
        .map(|t| t["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(file_scope, vec!["Greeting"]);
}

/// A property's signature writes its `readonly` and `lateinit` modifiers
/// before the type, and an ordinary property's signature is its type and name.
// covers: tools:cli/nvs-meta-json
#[test]
fn a_property_signature_carries_lateinit_and_readonly() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/meta/property-modifiers.nvs")
        .display()
        .to_string();
    let program = program(&["--json", &entry]);

    let order = declared(&program, "classes", "Order");
    let signature = |name: &str| declared(&order, "members", name)["signature"].clone();
    assert_eq!(signature("$total"), "int $total");
    assert_eq!(signature("$buyer"), "lateinit ?Customer $buyer");
    assert_eq!(signature("$id"), "readonly int $id");
}

/// Every user property carries its declared type under `type`, without its
/// `readonly` and `lateinit` modifiers, a promoted constructor parameter
/// included. A method carries `params` with each parameter's `type` and
/// `default` as written, and `returns`. A constructor writes no return type, so
/// it has no `returns`. Each value is exact, because a consumer that generates
/// types from this document reads these keys and never parses `signature`.
// covers: tools:cli/nvs-meta-json
#[test]
fn a_user_property_and_parameter_carry_their_declared_type() {
    let dir = nvs_repo::scratch("meta-declared-types");
    std::fs::write(dir.join("nvs.toml"), "").expect("the project file is written");
    std::fs::write(
        dir.join("main.nvs"),
        "<?nvs\nclass Customer\n{\n    public string $name = 'Ada';\n}\n\n\
         class Basket\n{\n    public array<string> $tags = [];\n    \
         public readonly ?int $count;\n    public lateinit ?Customer $buyer;\n\n    \
         public function constructor(?int $count, public string $label = 'main')\n    {\n        \
         $this->count = $count;\n    }\n\n    \
         public function weigh(string $tag, int ...$weights): array<string>\n    {\n        \
         return $this->tags;\n    }\n}\n\n\
         var $basket = new Basket(2);\necho $basket->label, \"\\n\";\n",
    )
    .expect("the entry is written");

    let entry = dir.join("main.nvs").display().to_string();
    let program = program(&["--json", &entry]);
    let basket = declared(&program, "classes", "Basket");
    let member = |name: &str| declared(&basket, "members", name);

    assert_eq!(member("$tags")["type"], "array<string>");
    assert_eq!(member("$count")["type"], "?int");
    assert_eq!(member("$count")["signature"], "readonly ?int $count");
    assert_eq!(member("$buyer")["type"], "?Customer");
    assert_eq!(member("$label")["type"], "string");

    let constructor = member("constructor");
    assert_eq!(
        constructor["params"],
        serde_json::json!([
            { "name": "count", "type": "?int" },
            { "name": "label", "type": "string", "default": "'main'" },
        ])
    );
    assert!(constructor.get("returns").is_none(), "{constructor}");

    let weigh = member("weigh");
    assert_eq!(
        weigh["params"],
        serde_json::json!([
            { "name": "tag", "type": "string" },
            { "name": "weights", "type": "int", "variadic": true },
        ])
    );
    assert_eq!(weigh["returns"], "array<string>");
}

/// A `secret` written as a parameter's default or a constant's value is masked in
/// each key that has its text, and a plain one beside it is not
/// (`rule:security/redaction-reaches-the-tools-own-renderings`).
#[test]
fn a_secret_default_and_a_secret_constant_are_masked() {
    let dir = nvs_repo::scratch("meta-secret-text");
    std::fs::write(dir.join("nvs.toml"), "").expect("the project file is written");
    let entry = dir.join("main.nvs");
    std::fs::write(
        &entry,
        "<?nvs\nclass Client\n{\n    public const secret string KEY = 'hunter2';\n    \
         public const string NAME = 'shop';\n\n    \
         public static function open(secret string $key = 'hunter2', string $host = 'a'): void\n    \
         {\n    }\n}\n\nClient::open();\n",
    )
    .expect("the entry is written");

    let program = program(&["--json", &entry.display().to_string()]);
    let client = declared(&program, "classes", "Client");
    assert_eq!(declared(&client, "constants", "KEY")["value"], "'*******'");
    assert_eq!(declared(&client, "constants", "NAME")["value"], "'shop'");
    let open = declared(&client, "members", "open");
    assert_eq!(open["params"][0]["default"], "'*******'");
    assert_eq!(open["params"][1]["default"], "'a'");
    assert!(!program.to_string().contains("hunter2"), "{program}");
}

/// An enum a class body owns is emitted inside its owner's entry, under an
/// `enums` key and in the card shape a file-scope enum has, named
/// `Shop\Order::Status`: the name a program sees (`rule:enums/reflection`).
/// The file-scope roster does not list it a second time, so a program that
/// declares no enum at file scope has no top-level `enums` key.
// covers: lang:enums/an-enum-inside-a-class
#[test]
fn a_class_scoped_enum_is_listed_under_its_owner() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/meta/owned-enum.nvs")
        .display()
        .to_string();
    let program = program(&["--json", &entry]);

    let order = declared(&program, "classes", "Shop\\Order");
    assert_eq!(
        declared(&order, "enums", "Shop\\Order::Status"),
        serde_json::json!({
            "name": "Shop\\Order::Status",
            "backing": "uint",
            "cases": [
                { "name": "Open", "doc": { "short": "Placed and not paid yet." } },
                { "name": "Paid", "value": "5" },
            ],
            "doc": { "short": "Where an order is in its life." },
        })
    );
    // An owned enum is not a member: its cases are values, not a property.
    let names: Vec<&str> = order["members"]
        .as_array()
        .expect("`members` is an array")
        .iter()
        .map(|m| m["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, vec!["$status"]);
    assert!(
        program.get("enums").is_none(),
        "the file-scope roster is empty"
    );
}

/// An `extend` block is a row of its own under `blocks`, never one of
/// `classes`: `kind` `extend`, its own qualified `name`, the fully qualified
/// `target` it adds to, and its members and constants in a class row's shape,
/// each with its `///` card and its visibility, a private one included.
#[test]
fn an_extend_block_is_written_with_its_target_and_members() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/meta/extend-block.nvs")
        .display()
        .to_string();
    let program = program(&["--json", &entry]);

    assert_eq!(
        declared(&program, "blocks", "App\\Time\\BusinessDays"),
        serde_json::json!({
            "name": "App\\Time\\BusinessDays",
            "kind": "extend",
            "target": "Core\\Time\\Date",
            "members": [
                {
                    "name": "isBusinessDay",
                    "kind": "instance",
                    "visibility": "public",
                    "signature": "isBusinessDay(): bool",
                    "returns": "bool",
                    "doc": { "short": "Whether the date is a business day." },
                },
                {
                    "name": "newYear",
                    "kind": "static",
                    "visibility": "public",
                    "signature": "newYear(int $year): Date",
                    "params": [{ "name": "year", "type": "int" }],
                    "returns": "Date",
                    "names": ["year"],
                    "doc": { "short": "The first day of a year." },
                },
                {
                    "name": "isWeekend",
                    "kind": "instance",
                    "visibility": "private",
                    "signature": "isWeekend(): bool",
                    "returns": "bool",
                },
            ],
            "constants": [
                {
                    "name": "PER_WEEK",
                    "visibility": "public",
                    "type": "int",
                    "value": "5",
                    "doc": { "short": "How many business days a week has." },
                },
            ],
            "doc": { "short": "Business days on a date." },
        })
    );
    assert!(
        program.get("classes").is_none(),
        "a block declares no class"
    );
}

/// A `@see` file target written in a required file is listed relative to the
/// entry's folder, with `/` separators and its anchor, so a consumer finds the
/// file without knowing which file wrote the tag. A member target is unchanged.
#[test]
fn a_see_file_target_is_written_from_the_program_root() {
    // covers: lang:programs/doc-comments
    let dir = nvs_repo::scratch("meta-see-file");
    std::fs::write(dir.join("nvs.toml"), "").expect("the project file is written");
    std::fs::create_dir_all(dir.join("lib")).expect("lib is created");
    std::fs::create_dir_all(dir.join("docs")).expect("docs is created");
    std::fs::write(
        dir.join("docs/guide.md"),
        "# Guide\n\n## Setting up\n\nText.\n",
    )
    .expect("the guide is written");
    std::fs::write(
        dir.join("lib/shop.nvs"),
        "<?nvs\n/// A shop.\n///\n/// @see ../docs/guide.md#setting-up\n/// @see Shop::open\n\
         class Shop {\n    /// Opens the shop.\n    ///\n    /// @see ./shop.nvs\n    \
         public function open(): int {\n        return 1;\n    }\n}\n",
    )
    .expect("the library is written");
    std::fs::write(
        dir.join("main.nvs"),
        "<?nvs\nrequire \"lib/shop.nvs\";\necho (new Shop())->open(), \"\\n\";\n",
    )
    .expect("the entry is written");

    let entry = dir.join("main.nvs").display().to_string();
    let program = program(&["--json", &entry]);
    let shop = declared(&program, "classes", "Shop");
    assert_eq!(
        shop["doc"]["see"],
        serde_json::json!(["docs/guide.md#setting-up", "Shop::open"])
    );
    let open = shop["members"]
        .as_array()
        .expect("members")
        .iter()
        .find(|member| member["name"] == "open")
        .expect("open is listed")
        .clone();
    assert_eq!(open["doc"]["see"], serde_json::json!(["lib/shop.nvs"]));
}

/// A user declaration's card is the `///` run above it: its prose under
/// `short`, its `@see` targets and its `@example` paths as their own lists, and
/// the registry's omission rule over all three — an undocumented declaration
/// has no `doc` key, and neither tag list is ever emitted empty.
#[test]
fn a_user_declarations_shape_carries_prose_see_and_example() {
    let program = program(&["--json", &fixture()]);
    let greeter = declared(&program, "classes", "Greeter");

    assert_eq!(
        greeter["doc"],
        serde_json::json!({
            "short": "Greets somebody by name.",
            "see": ["Greeter::greet"],
            "example": ["examples/greeting.nvs"],
        })
    );
    assert_eq!(
        greeter["members"][2]["doc"],
        serde_json::json!({
            "short": "Greets `$who`, and remembers the name.",
            "see": [r"Core\Str::length"],
            "example": ["examples/greeting.nvs"],
        })
    );

    // The static member is documented with prose and no tag, so it carries a
    // `short` and neither list — an empty array would read as "documented with
    // no targets" rather than "no tag written".
    assert_eq!(
        greeter["members"][3]["doc"],
        serde_json::json!({ "short": "Greets nobody in particular." })
    );

    // The constructor carries no `///` at all, so it carries no card.
    assert!(greeter["members"][1]["doc"].is_null());

    let volume = declared(&program, "enums", "Volume");
    assert_eq!(
        volume["doc"],
        serde_json::json!({ "short": "How loudly to greet." })
    );
    assert_eq!(
        volume["cases"][0]["doc"],
        serde_json::json!({ "short": "Barely audible." })
    );
}

/// A user method's card has the `Core` card's keys: `params` in signature order,
/// a wrapped sentence joined into one, `return`, and `errors` as `{error,
/// desc}`. A promoted constructor parameter is listed as a property, and its
/// `@param` is its card. The fixture is in the formatter's corpus, so its
/// `@param` lines are in signature order; `doc.rs`'s `TAGGED` writes them out
/// of order, and both commands read them through `DocComment::params`.
// covers: tools:cli/nvs-meta-json
#[test]
fn a_user_method_card_has_the_core_card_shape() {
    let tags = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/meta/tags.nvs")
        .display()
        .to_string();
    let program = program(&["--json", &tags]);
    let till = declared(&program, "classes", "Till");
    let members = till["members"].as_array().expect("`members` is an array");
    let named = |name: &str| {
        members
            .iter()
            .find(|member| member["name"] == name)
            .unwrap_or_else(|| panic!("{name} is a member: {till}"))
    };

    assert_eq!(
        named("charge")["names"],
        serde_json::json!(["cents", "card"])
    );
    assert_eq!(
        named("charge")["doc"],
        serde_json::json!({
            "short": "Charges an amount to a card.",
            "params": [
                { "name": "cents", "desc": "the amount, in cents.\nA negative amount is a refund." },
                { "name": "card", "desc": "the card to charge" },
            ],
            "return": "the total this till has taken",
            "errors": [{ "error": "Declined", "desc": "when the bank declines the card" }],
        })
    );
    assert_eq!(
        named("constructor")["doc"],
        serde_json::json!({
            "short": "Opens a till.",
            "params": [{ "name": "owner", "desc": "who runs this till" }],
        })
    );
    let owner = named("$owner");
    assert_eq!(owner["kind"], "property");
    assert_eq!(owner["signature"], "string $owner");
    assert_eq!(owner["type"], "string");
    assert_eq!(
        owner["doc"],
        serde_json::json!({ "short": "who runs this till" })
    );
}

/// A class names its parent under `extends` and its interfaces under
/// `implements`, and an interface names the interfaces it extends under an
/// `extends` list. Every name is fully qualified: the fixture writes `Item` and
/// `Named` by their short names inside `namespace Shop;`, and the document says
/// `Shop\Item` and `Shop\Named`. A declaration with no lineage carries neither
/// key, by the registry's omission rule.
#[test]
fn a_user_class_names_its_parent_and_interfaces_fully_qualified() {
    let lineage = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/meta/lineage.nvs")
        .display()
        .to_string();
    let program = program(&["--json", &lineage]);

    let post = declared(&program, "classes", r"Shop\Post");
    assert_eq!(post["extends"], r"Shop\Item");
    assert_eq!(post["implements"], serde_json::json!([r"Shop\Named"]));

    let named = declared(&program, "interfaces", r"Shop\Named");
    assert_eq!(named["extends"], serde_json::json!([r"Shop\Printable"]));

    let item = declared(&program, "classes", r"Shop\Item");
    assert!(item.get("extends").is_none(), "`extends` was emitted empty");
    assert!(
        item.get("implements").is_none(),
        "`implements` was emitted empty"
    );
    let printable = declared(&program, "interfaces", r"Shop\Printable");
    assert!(
        printable.get("extends").is_none(),
        "`extends` was emitted empty"
    );
}

/// A class with a `#[Json\Derive]` codec carries `json`, its object schema as
/// `nvs build --openapi` writes it: the parent's renamed field is there, the
/// skipped field is not, a set of allowed values is an `enum`, and a nested
/// class is a `$ref` into the program's `schemas` map. A class with no codec has
/// no `json` key.
// covers: tools:cli/nvs-meta-json
#[test]
fn a_derived_class_carries_its_json_schema() {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/meta/derive.nvs")
        .display()
        .to_string();
    let program = program(&["--json", &entry]);

    let post = declared(&program, "classes", r"Shop\Post");
    assert_eq!(
        post["json"],
        serde_json::json!({
            "type": "object",
            "properties": {
                "id": { "type": "integer" },
                "state": { "type": "string", "enum": ["draft", "live"] },
                "author": { "$ref": "#/program/schemas/Shop.Author" },
            },
            "required": ["id", "state", "author"],
        })
    );
    assert_eq!(
        program["schemas"],
        serde_json::json!({
            "Shop.Author": {
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"],
            },
        })
    );

    for plain in [r"Shop\Entity", r"Shop\Price"] {
        let class = declared(&program, "classes", plain);
        assert!(class.get("json").is_none(), "{plain} has no codec");
    }
}

/// The registry document's rosters, and the one this adds beside them.
fn roster(document: &serde_json::Value, key: &str) -> Vec<serde_json::Value> {
    document[key]
        .as_array()
        .unwrap_or_else(|| panic!("`{key}` is an array"))
        .clone()
}

/// `capabilities` is a top-level roster like the four beside it, and it carries
/// what `nvs_stdlib::registry::CAPABILITIES` declares: a class, a member, and
/// the capability only where the row names one. A row naming none has no
/// `capability` key rather than a `null` one, which is `rule:tooling/meta-json`'s
/// omission rule and the only spelling of "needs nothing" a consumer can tell
/// from "not written".
#[test]
fn the_meta_document_carries_a_capabilities_roster_beside_its_other_four() {
    let (doc, ok) = meta(&["--json"]);
    assert!(ok, "the registry dump succeeds");
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");

    for key in ["exceptions", "interfaces", "attributes", "directives"] {
        assert!(!roster(&document, key).is_empty(), "`{key}` is populated");
    }
    let capabilities = roster(&document, "capabilities");
    assert!(
        !capabilities.is_empty(),
        "`capabilities` is populated beside them"
    );
    // A class none of whose members reaches a door has one row with its reason.
    let needs_none = roster(&document, "needsNone");
    assert!(
        needs_none
            .iter()
            .any(|row| row["class"] == r"Core\Str" && row["reason"].is_string()),
        "`needsNone` names `Core\\Str` with a reason"
    );
    let options = roster(&document, "optionCapabilities");
    assert!(
        options
            .iter()
            .any(|row| row["option"] == "tlsVerify" && row["capability"] == "tls.insecure"),
        "`optionCapabilities` names `tlsVerify` with its capability"
    );

    let row = |class: &str, member: &str| {
        capabilities
            .iter()
            .find(|r| r["class"] == class && r["member"] == member)
            .unwrap_or_else(|| panic!("{class}::{member} has a row"))
            .clone()
    };

    // A gated member names the capability in the spelling `nvs.toml` grants it
    // under, so the string is pasteable into a configuration file as it stands.
    assert_eq!(
        row(r"Core\IO", "read"),
        serde_json::json!({ "class": r"Core\IO", "member": "read", "capability": "fs.read" })
    );
    // An ungated member is the same row without the key.
    assert_eq!(
        row(r"Core\IO", "stdin"),
        serde_json::json!({ "class": r"Core\IO", "member": "stdin" })
    );
}

/// Every row of the roster resolves inside the same document, so a consumer can
/// join `(class, member)` onto a member's card without reaching for anything
/// this command did not print. `nvs-stdlib`'s completeness test holds the table
/// against the registry; this holds the *document* against itself, which is what
/// a consumer outside the binary actually has.
#[test]
fn every_capabilities_row_names_a_class_and_member_the_registry_holds() {
    let (doc, ok) = meta(&["--json"]);
    assert!(ok, "the registry dump succeeds");
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");

    for row in roster(&document, "capabilities") {
        let class = row["class"].as_str().expect("a row names a class");
        let name = row["member"].as_str().expect("a row names a member");
        // `member` panics with the pair's own spelling when either half misses,
        // which is the message this case exists to produce.
        let found = member(&document, class, name);
        assert_eq!(
            found["name"], name,
            "{class}::{name} resolves in the document"
        );
    }
}

/// The join is at render time and nothing is pushed onto a member row:
/// `rule:security/capability-declaration-is-one-table`'s second paragraph
/// rejects a per-member field, and a field appearing here later would be that
/// shape arriving through the document instead of through the table.
#[test]
fn no_member_row_gained_a_capability_field() {
    let (doc, ok) = meta(&["--json"]);
    assert!(ok, "the registry dump succeeds");
    let document: serde_json::Value = serde_json::from_str(&doc).expect("the document is JSON");

    for class in roster(&document, "classes") {
        let name = class["name"].as_str().expect("a class names itself");
        for member in class["members"].as_array().into_iter().flatten() {
            assert!(
                member["capability"].is_null(),
                "{name}::{} carries no capability field",
                member["name"]
            );
        }
    }
}

/// The attack written against this command: doc comments holding quotes, a
/// backslash, `?>`, a tab, a right-to-left mark and text shaped like JSON. The
/// document is one valid JSON value, and each prose line comes back exactly as
/// the `///` run wrote it.
// covers: tools:cli/nvs-meta-json
#[test]
fn meta_json_carries_doc_comments_that_json_must_escape_unchanged() {
    let attack = nvs_repo::path("tests")
        .join("hostile")
        .join("tools")
        .join("cli")
        .join("nvs-meta-json")
        .join("01-doc-comments-that-are-hard-to-write-as-json.nvs");
    let program = program(&["--json", &attack.display().to_string()]);

    let hard = declared(&program, "classes", "Hard");
    assert_eq!(
        hard["doc"]["short"],
        r#"1. Quotes "like this", a backslash \ and a closing tag ?> in the text."#
    );
    assert_eq!(hard["doc"]["see"], serde_json::json!(["Hard::quoted"]));
    assert_eq!(
        hard["members"][0]["doc"]["short"],
        "2. Text that is not ASCII: café, 日本, 😀, and a right-to-left mark \u{200f} here."
    );
    assert_eq!(
        hard["members"][1]["doc"]["short"],
        r#"3. Text that looks like JSON: {"key": [1, 2]}, and `*/` that does not end anything."#
    );
    assert_eq!(
        hard["members"][1]["signature"],
        r#"quoted(string $text = "\"\\\n"): string"#
    );

    let mode = declared(&program, "enums", "Mode");
    assert_eq!(
        mode["cases"][0]["doc"]["short"],
        "The first case.\tA tab is before this sentence."
    );
}
