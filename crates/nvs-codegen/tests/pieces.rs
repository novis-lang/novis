//! `nvs_codegen::compile_pieces` compiles only the functions whose key the
//! caller does not hold, and a function's piece names every target so that
//! the piece is the same wherever the function sits in the program.
//!
//! See `tests/common/mod.rs` for the shared fixtures.

mod common;

use common::*;
use nvs_codegen::pieces::{Records, RelocKind, Target};

/// Two classes and a script that calls both. `body` is `A::first`'s return
/// expression, and `before` is a class declared ahead of both.
fn program(before: &str, body: &str) -> String {
    format!(
        "<?nvs
{before}
class A {{
    public static function first(int $n): int {{
        echo \"a\";
        return {body};
    }}
}}
class B {{
    public static function second(int $n): int {{
        if ($n > 2) {{
            echo \"b\";
        }}
        return A::first($n) * 3;
    }}
}}
echo A::first(1), B::second(3);
"
    )
}

/// A class on one line, so the functions after it keep their lines: a
/// backtrace prints them, so they are in a function's key and its literals.
const PADDING: &str = "class Pad { public static function grow(int $n): int { if ($n > 1) { echo \"1\"; } if ($n > 2) { echo \"2\"; } return $n; } }";

#[test]
fn a_function_whose_key_is_held_is_not_compiled() {
    let before = lower(&program("", "$n + 1"));
    let after = lower(&program("", "$n + 1 + $n * 7"));

    let all = nvs_codegen::compile_pieces(
        &before,
        &|_, _| false,
        &Records::default(),
        &Default::default(),
    )
    .expect("the fixture compiles");
    assert_eq!(
        all.keys,
        nvs_codegen::function_keys(&before).expect("the fixture emits"),
        "the pieces' keys are not the keys `function_keys` gives"
    );
    assert_eq!(
        all.compiled.len(),
        before.functions.len(),
        "a compile that holds no key did not compile every function"
    );
    for piece in &all.compiled {
        assert!(
            piece
                .relocs
                .iter()
                .all(|reloc| reloc.kind != RelocKind::Other),
            "`{}` has a relocation kind no loader places",
            piece.name
        );
    }

    let held: Vec<[u8; 32]> = all.keys.iter().map(|(_, key)| *key).collect();
    let edited = nvs_codegen::compile_pieces(
        &after,
        &|_, key| held.contains(key),
        &Records::default(),
        &Default::default(),
    )
    .expect("the edit compiles");
    let compiled: Vec<&str> = edited.compiled.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        compiled,
        ["A::first"],
        "a body edit compiled other functions"
    );
    let none = nvs_codegen::compile_pieces(
        &before,
        &|_, key| held.contains(key),
        &Records::default(),
        &Default::default(),
    )
    .expect("the fixture compiles");
    assert!(
        none.compiled.is_empty(),
        "an unchanged program compiled a function"
    );
}

/// With the last compile's records, a body edit emits the one function it moved. Every other
/// function takes its key from its record, and that key is the one a fresh emit gives. A
/// declaration edit that moves a property's slot emits the function that reads the slot.
#[test]
fn a_function_whose_record_holds_is_not_emitted() {
    let before = lower(&program("", "$n + 1"));
    let after = lower(&program("", "$n + 1 + $n * 7"));
    let all = nvs_codegen::compile_pieces(
        &before,
        &|_, _| false,
        &Records::default(),
        &Default::default(),
    )
    .expect("the fixture compiles");
    assert_eq!(
        all.emitted,
        before.functions.len(),
        "a first compile emits every function"
    );
    let held: Vec<[u8; 32]> = all.keys.iter().map(|(_, key)| *key).collect();
    let edited = nvs_codegen::compile_pieces(
        &after,
        &|_, key| held.contains(key),
        &all.records,
        &Default::default(),
    )
    .expect("the edit compiles");
    assert_eq!(edited.emitted, 1, "a body edit emits `A::first` alone");
    assert_eq!(
        edited.keys,
        nvs_codegen::function_keys(&after).expect("the edit emits"),
        "a key taken from a record is not the key a fresh emit gives"
    );

    // `B::get` reads the slot of `$y`, which a property added before it moves.
    let slots = |extra: &str| {
        lower(&format!(
            "<?nvs
class B {{
    {extra}public int $y = 2;
    public function get(): int {{
        return $this->y;
    }}
}}
echo (new B())->get();
"
        ))
    };
    let (first, moved) = (slots(""), slots("public int $x = 1;\n    "));
    let all = nvs_codegen::compile_pieces(
        &first,
        &|_, _| false,
        &Records::default(),
        &Default::default(),
    )
    .expect("the fixture compiles");
    let held: Vec<[u8; 32]> = all.keys.iter().map(|(_, key)| *key).collect();
    let edited = nvs_codegen::compile_pieces(
        &moved,
        &|_, key| held.contains(key),
        &all.records,
        &Default::default(),
    )
    .expect("the edit compiles");
    assert_eq!(
        edited.keys,
        nvs_codegen::function_keys(&moved).expect("the edit emits"),
        "a function whose read slot moved kept its old key"
    );
    assert!(
        edited.compiled.iter().any(|piece| piece.name == "B::get"),
        "`B::get` reads the moved slot and is compiled again"
    );
}

/// A stub stands in for a function whose file was not lowered again: with its record holding,
/// it keeps its key and gives the same unit tables as the function. A stub whose record does
/// not hold cannot be emitted, and the compile says which function needs lowering.
#[test]
fn a_stub_whose_record_holds_keeps_its_key_and_one_that_does_not_needs_lowering() {
    let before = lower(&program("", "$n + 1"));
    let mut after = lower(&program("", "$n + 1 + $n * 7"));
    let all = nvs_codegen::compile_pieces(
        &before,
        &|_, _| false,
        &Records::default(),
        &Default::default(),
    )
    .expect("the fixture compiles");
    let held: Vec<[u8; 32]> = all.keys.iter().map(|(_, key)| *key).collect();
    let fresh = nvs_codegen::function_keys(&after).expect("the edit emits");
    let (sites, copies) = (after.query_sites(), after.copy_site_rows());
    for function in &mut after.functions {
        if &*function.name != "A::first" {
            let ir = all.records[&*function.name].ir;
            *function = function.to_stub(ir);
        }
    }
    assert_eq!(
        (after.query_sites(), after.copy_site_rows()),
        (sites, copies),
        "a stub gives other rows than its function"
    );
    let edited = nvs_codegen::compile_pieces(
        &after,
        &|_, key| held.contains(key),
        &all.records,
        &Default::default(),
    )
    .expect("a program of stubs and one lowered function compiles");
    assert_eq!(edited.emitted, 1, "a stub was emitted");
    assert_eq!(edited.keys, fresh, "a stub's key is not a fresh emit's");

    // A stub whose digest is not the recorded one has no record that holds. It must be
    // emitted, and a stub has no blocks to emit.
    let mut unrecorded = lower(&program("", "$n + 1"));
    let first = unrecorded
        .functions
        .iter_mut()
        .find(|function| &*function.name == "A::first")
        .expect("the fixture has `A::first`");
    *first = first.to_stub([0; 32]);
    let error = nvs_codegen::compile_pieces(
        &unrecorded,
        &|_, key| held.contains(key),
        &all.records,
        &Default::default(),
    )
    .expect_err("a stub with no record holding was compiled");
    assert!(
        matches!(&error, nvs_codegen::CodegenError::NotLowered(name) if name == "A::first"),
        "the compile did not ask for `A::first` to be lowered: {error}"
    );
}

#[test]
fn a_piece_is_the_same_wherever_its_function_sits() {
    let near = lower(&program("", "$n + 1"));
    let far = lower(&program(PADDING, "$n + 1"));
    let near = nvs_codegen::compile_pieces(
        &near,
        &|_, _| false,
        &Records::default(),
        &Default::default(),
    )
    .expect("the near fixture compiles");
    let far = nvs_codegen::compile_pieces(
        &far,
        &|_, _| false,
        &Records::default(),
        &Default::default(),
    )
    .expect("the far fixture compiles");
    let second = |pieces: &nvs_codegen::pieces::Pieces| {
        pieces
            .compiled
            .iter()
            .find(|piece| piece.name == "B::second")
            .cloned()
            .expect("the fixture has `B::second`")
    };
    let (near_second, far_second) = (second(&near), second(&far));
    assert_eq!(
        near_second, far_second,
        "`B::second`'s piece changed when a class was declared before it"
    );
    // The piece calls `A::first` by its name, so the case reaches a target
    // whose symbol carries a program index.
    assert!(
        near_second
            .relocs
            .iter()
            .any(|reloc| reloc.target == Target::Function("A::first".to_owned())),
        "`B::second` does not name `A::first` as a function target"
    );
    let literals = near.literals_for(&[&near_second]);
    assert_eq!(
        literals,
        far.literals_for(&[&far_second]),
        "`B::second`'s literals changed when a class was declared before it"
    );
    assert!(!literals.is_empty(), "`B::second` reaches no literal");
}
