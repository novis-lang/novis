//! `rule:classes/this-method-names-the-method-that-contains-it`'s
//! `Core\Reflect::thisMethod`, lowered: each call is the string constant the
//! checker folded it to, and no instruction calls the member's symbol.
//!
//! The symbol's body throws, so a call that slipped past the fold would still
//! compile and fail at run time. What this asserts is therefore the *absence*
//! of the call beside the presence of the constant.

use nvs_diagnostics::{Diagnostics, SourceMap};
use nvs_ir::ir::{InstKind, Program};

/// Parse, resolve, check, lower — `nvs-cli`'s own `front_end` order, panicking
/// on the first phase that reports.
fn compile(src: &str) -> Program {
    let mut map = SourceMap::new();
    let id = map.add("<script>", src);
    let mut diags = Diagnostics::new();

    let stmts = nvs_syntax::parse_file(map.file(id), &mut diags);
    nvs_syntax::check_declarations(&stmts, map.file(id), &mut diags);
    assert!(!diags.has_errors(), "fixture failed to parse: {diags:?}");

    let module = nvs_hir::resolve_file(&stmts, map.file(id), &mut diags);
    assert!(!diags.has_errors(), "fixture failed to resolve: {diags:?}");

    let files = [nvs_types::ProgramFile {
        src: map.file(id),
        stmts: &stmts,
    }];
    let mut interner = nvs_types::TypeInterner::new();
    let mut exprs = nvs_types::ExprTypeTable::new();
    let enums = nvs_types::check_program(&files, &module, &mut interner, &mut exprs, &mut diags);
    assert!(!diags.has_errors(), "fixture failed to check: {diags:?}");

    let layouts = nvs_types::build_class_layouts(&files, &module.graph);
    nvs_ir::lower::lower_program_reusing(
        "<script>",
        &files,
        &exprs,
        &interner,
        &enums,
        &layouts,
        nvs_ir::lower::Tests::Omit,
        None,
    )
    .expect("with nothing reusable, every file is lowered")
    .0
}

/// Every instruction the program lowered to, across every function.
fn insts(program: &Program) -> impl Iterator<Item = &InstKind> {
    program
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .flat_map(|block| &block.insts)
        .map(|inst| &inst.kind)
}

/// A call in a method and a call in an anonymous function inside another
/// method become string constants naming each method, and nothing calls the
/// member's symbol.
// covers: Core\Reflect::thisMethod
#[test]
fn this_method_lowers_to_a_string_constant() {
    let program = compile(
        "<?nvs\nclass Cart {\n    public function save(): string {\n        \
         return Core\\Reflect::thisMethod();\n    }\n    \
         public function later(): callable(): string {\n        \
         return fn (): string => Core\\Reflect::thisMethod();\n    }\n}\n\
         var $cart = new Cart();\necho $cart->save(), \"\\n\";\n",
    );
    let calls: Vec<&str> = insts(&program)
        .filter_map(|kind| match kind {
            InstKind::CoreCall { symbol, .. } => Some(*symbol),
            _ => None,
        })
        .filter(|symbol| *symbol == "nvs_core_reflect_this_method")
        .collect();
    assert!(calls.is_empty(), "{calls:?}");

    let names: Vec<&str> = insts(&program)
        .filter_map(|kind| match kind {
            InstKind::ConstStr(text) if matches!(text.as_str(), "save" | "later") => {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(names.contains(&"save"), "{names:?}");
    assert!(names.contains(&"later"), "{names:?}");
}
