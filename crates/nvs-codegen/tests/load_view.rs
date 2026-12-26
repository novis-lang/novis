//! A program's load view (`nvs_ir::Program::load_view`) is what a start from the whole-program
//! manifest decodes in place of lowering. The unit's loader builds its descriptors from it, so
//! the view must come back from the store exactly as it was written, constant arrays, class
//! constants, defaults, statics and enums included.

use nvs_diagnostics::{Diagnostics, SourceId, SourceMap};

const SOURCE: &str = "<?nvs
enum Size: int {
    Small = 1,
    Large = 2,
}

class Shop {
    public const int LIMIT = 3;
    public static int $count = 0;
    public string $name = \"shop\";
    public Size $size = Size::Small;
    private secret string $token = \"key\";

    public function signed(secret string $with): secret string {
        return $this->token . $with;
    }

    public function sizes(): array {
        return [1, 2, 3];
    }
}

Shop $shop = new Shop();
Shop::$count = Shop::LIMIT;
echo Core\\Arr::count($shop->sizes()), $shop->name, Shop::$count;
";

/// The whole front end over `SOURCE`, lowered, and the id of its one file.
fn lowered() -> (nvs_ir::Program, SourceId) {
    let mut map = SourceMap::new();
    let id = map.add("load_view.nvs", SOURCE);
    let src = map.file(id);
    let mut diags = Diagnostics::new();
    let stmts = nvs_syntax::parse_file(src, &mut diags);
    let module = nvs_hir::resolve_file(&stmts, src, &mut diags);
    let mut interner = nvs_types::TypeInterner::new();
    let mut exprs = nvs_types::ExprTypeTable::new();
    let files = [nvs_types::ProgramFile { src, stmts: &stmts }];
    let enums = nvs_types::check_program(&files, &module, &mut interner, &mut exprs, &mut diags);
    assert!(
        !diags.has_errors(),
        "the fixture does not type-check: {:?}",
        diags.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
    );
    let layouts = nvs_types::build_class_layouts(&files, &module.graph);
    let program = nvs_ir::lower::lower_file(
        nvs_ir::lower::ENTRY_SCRIPT_LABEL,
        &stmts,
        src,
        &exprs,
        &interner,
        &enums,
        &layouts,
    );
    (program, id)
}

#[test]
fn a_load_view_round_trips_and_builds_the_same_descriptors() {
    let (program, id) = lowered();
    let view = program.load_view(|_| None);
    assert_eq!(view.functions.len(), program.functions.len());
    assert!(
        view.functions
            .iter()
            .all(|function| function.stub.is_some())
    );
    assert!(
        view.functions
            .iter()
            .any(|function| function.constant_arrays().next().is_some()),
        "the fixture reads a constant array"
    );
    let shop = view
        .classes
        .iter()
        .find(|class| class.label == "Shop")
        .expect("the view has the class");
    assert!(!shop.constants.is_empty() && !shop.defaults.is_empty());
    // The run time refuses an erased read of a secret by these three lists. An empty one
    // refuses nothing, so the comparisons below need a class that fills each.
    assert_eq!(
        shop.secret_fields.iter().filter(|&&secret| secret).count(),
        1
    );
    assert_eq!(shop.secret_returns, ["signed"]);
    assert_eq!(shop.secret_params, [("signed".to_owned(), 0)]);
    assert!(!view.statics.is_empty() && !view.enums.is_empty());

    let bytes = view.encode_load_view(&[id]).expect("the view encodes");
    let decoded = nvs_ir::Program::decode_load_view(&bytes, &[id]).expect("the view decodes");
    // A stub holds hash sets, whose Debug order depends on their capacity, so stubs are
    // compared by their own equality and every other part by how it prints.
    assert_eq!(decoded.functions.len(), view.functions.len());
    for (back, sent) in decoded.functions.iter().zip(&view.functions) {
        assert_eq!(back.name, sent.name);
        assert_eq!(back.stub, sent.stub, "{}", sent.name);
        assert_eq!(back.stmt_spans, sent.stmt_spans, "{}", sent.name);
        assert_eq!(format!("{:?}", back.params), format!("{:?}", sent.params));
        assert_eq!(
            format!("{:?}", back.param_checks),
            format!("{:?}", sent.param_checks)
        );
    }
    let back = decoded
        .classes
        .iter()
        .find(|class| class.label == "Shop")
        .expect("the decoded view has the class");
    assert_eq!(back.secret_fields, shop.secret_fields);
    assert_eq!(back.secret_returns, shop.secret_returns);
    assert_eq!(back.secret_params, shop.secret_params);
    assert_eq!(
        format!("{:?}", decoded.classes),
        format!("{:?}", view.classes)
    );
    assert_eq!(
        format!("{:?}", decoded.statics),
        format!("{:?}", view.statics)
    );
    assert_eq!(format!("{:?}", decoded.enums), format!("{:?}", view.enums));
    assert_eq!(
        format!("{:?}", decoded.shape_codecs),
        format!("{:?}", view.shape_codecs)
    );
    assert_eq!(
        format!("{:?}", decoded.copies),
        format!("{:?}", view.copies)
    );

    let cold = nvs_codegen::Descriptors::of(&program);
    let warm = nvs_codegen::Descriptors::of(&decoded);
    assert_eq!(warm.built(), cold.built());
    assert!(
        nvs_ir::Program::decode_load_view(&bytes[..bytes.len() - 1], &[id]).is_none(),
        "a truncated view does not decode"
    );
}
