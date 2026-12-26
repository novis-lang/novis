//! What a completion item does to a buffer, and when a list is offered at all.
//!
//! Here rather than under `tests/lsp/completion/` because `nvs_lsp::render`
//! freezes the row a client shows — the label, what is written after it, the
//! kind, the text at the right — and everything asserted below is a field a
//! client *acts* on or asks for later: the text an item replaces, the `use`
//! line it adds elsewhere, the order a tie is broken in, whether a request a
//! trigger character raised is answered, and the card `completionItem/resolve`
//! fills in. A case may not invent a rendering for those
//! (`rule:ide/an-lsp-answer-is-frozen-as-an-lspt-case`), so a Rust test holds
//! them, the way `tests/completion.rs` holds a PHP name's `insert_text`.
//!
//! The region half is here too, because it is the same decision seen from the
//! other request: the bytes `nvs/regions` stops reporting as HTML are exactly
//! the ones completion offers the open tags at.

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionTextEdit, Documentation, InsertTextFormat,
    Position, Range, TextEdit,
};
use nvs_diagnostics::{PositionEncoding, SourceMap};
use nvs_lsp::completion_files::CompletionFiles;
use nvs_lsp::{
    CheckScope, Client, Documents, SymbolIndex, analyse, card, completion, regions, uri_of,
};
use nvs_stdlib::registry;

/// What is offered at the end of `source`, which is where a developer types.
///
/// No document below ends in a newline, on purpose: the cursor at the last
/// byte of a file is outside every half-open span in it, and a list that is
/// only right one line above the end of the file is wrong in every new file.
fn offered(source: &str) -> Vec<CompletionItem> {
    offered_to(Client::default(), source)
}

/// A client that places the cursor and runs both of the editor's commands.
const EDITOR: Client = Client {
    snippets: true,
    suggest: true,
    parameter_hints: true,
    show_locations: false,
    run_tests: false,
    open: false,
    open_viewer: false,
    refresh_lenses: false,
    refresh_hints: false,
    rename_files: false,
    create_files: false,
    apply_edit: false,
    work_done_progress: false,
};

/// The mark a document below writes where its cursor is.
const CURSOR: &str = "<|>";

/// What `client` is offered at the [`CURSOR`] in `source`, or at its end
/// where it writes none.
fn offered_to(client: Client, source: &str) -> Vec<CompletionItem> {
    let dir = nvs_repo::scratch("lsp-completion-edit");
    offered_in(&dir.join("case.nvs"), client, source)
}

/// [`offered_to`], with the buffer opened under `path`. Nothing is written
/// there: the path only says which directory the document sits in.
fn offered_in(path: &std::path::Path, client: Client, source: &str) -> Vec<CompletionItem> {
    let cursor = source.find(CURSOR).unwrap_or(source.len());
    let source = source.replacen(CURSOR, "", 1);
    let uri = uri_of(path).expect("a test path is UTF-8");
    let mut documents = Documents::new();
    documents.open(uri.clone(), 1, source);
    let analysis = analyse(&documents, &uri).expect("an open document analyses");
    let index = SymbolIndex::build(&documents, CheckScope::Open, None);
    let at = u32::try_from(cursor).expect("a test document is short");
    completion::at(
        &analysis,
        &documents,
        &index,
        &CompletionFiles::default(),
        at,
        client,
        PositionEncoding::Utf8,
    )
}

/// What accepting the item labelled `label` writes, and the command it runs.
fn accepting(items: &[CompletionItem], label: &str) -> (String, Option<String>) {
    let item = named(items, label);
    (
        item.insert_text.clone().unwrap_or_else(|| label.to_owned()),
        item.command.as_ref().map(|command| command.command.clone()),
    )
}

/// Whether a trigger character typed at the end of `source` is answered.
fn triggered(source: &str) -> bool {
    let dir = nvs_repo::scratch("lsp-completion-trigger");
    let uri = uri_of(&dir.join("case.nvs")).expect("a scratch path is UTF-8");
    let mut documents = Documents::new();
    documents.open(uri.clone(), 1, source.to_owned());
    let analysis = analyse(&documents, &uri).expect("an open document analyses");
    let at = u32::try_from(source.len()).expect("a test document is short");
    completion::continues_a_trigger(&analysis, &CompletionFiles::default(), at)
}

/// The one item labelled `label`.
fn named<'a>(items: &'a [CompletionItem], label: &str) -> &'a CompletionItem {
    let mut found = items.iter().filter(|item| item.label == label);
    let item = found
        .next()
        .unwrap_or_else(|| panic!("`{label}` is offered"));
    assert!(found.next().is_none(), "`{label}` is offered once");
    item
}

/// An empty range at `line`:`character`, which is what an insertion is.
fn at(line: u32, character: u32) -> Range {
    let position = Position { line, character };
    Range {
        start: position,
        end: position,
    }
}

/// The item for a written class name is a class's whole name, and it replaces
/// all the text between the opening quote and the cursor, separators included.
#[test]
fn a_class_name_item_replaces_all_the_text_written() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("nvs-class-case.nvs");
    let source = "<?nvs\nnamespace App;\nclass User { }\n$c = 'App\\U<|>' as class<User>;";
    let items = offered_in(&here, EDITOR, source);
    assert_eq!(
        named(&items, "App\\User").text_edit,
        Some(CompletionTextEdit::Edit(TextEdit {
            range: Range {
                start: Position {
                    line: 3,
                    character: 6,
                },
                end: Position {
                    line: 3,
                    character: 11,
                },
            },
            new_text: "App\\User".to_owned(),
        }))
    );
}

/// A program with three routes and a `Core\Router` link written at the
/// [`CURSOR`] in `link`.
fn routed(link: &str) -> String {
    format!(
        "<?nvs\nclass Posts {{\n\
         #[Core\\Route(path: \"/posts\", method: Core\\Http\\Method::Get)]\n\
         #[Core\\Access(allow: Core\\Audience::Public)]\n\
         public function list(): string {{ return \"list\"; }}\n\
         #[Core\\Route(path: \"/posts/{{id}}\", method: Core\\Http\\Method::Get)]\n\
         #[Core\\Access(allow: Core\\Audience::Public)]\n\
         public function show(uint $id, #[Core\\Query] tainted string $sort = \"new\"): string {{ return \"post\"; }}\n\
         #[Core\\Route(path: \"/about\", method: Core\\Http\\Method::Get)]\n\
         #[Core\\Access(allow: Core\\Audience::Public)]\n\
         public function about(): string {{ return \"about\"; }}\n\
         }}\n{link}"
    )
}

/// What is offered at the [`CURSOR`] in `source`.
fn offered_with_routes(source: &str) -> Vec<CompletionItem> {
    let cursor = source.find(CURSOR).expect("the document marks its cursor");
    let source = source.replacen(CURSOR, "", 1);
    let dir = nvs_repo::scratch("lsp-completion-route");
    let uri = uri_of(&dir.join("case.nvs")).expect("a scratch path is UTF-8");
    let mut documents = Documents::new();
    documents.open(uri.clone(), 1, source);
    let analysis = analyse(&documents, &uri).expect("an open document analyses");
    let index = SymbolIndex::build(&documents, CheckScope::Open, None);
    completion::at(
        &analysis,
        &documents,
        &index,
        &CompletionFiles::default(),
        u32::try_from(cursor).expect("a test document is short"),
        EDITOR,
        PositionEncoding::Utf8,
    )
}

/// A key of a link's `$params` is offered the parameters of the route its
/// method reference names, from the same row the checker checks those keys
/// against, and a value in the same array is offered none of them.
#[test]
fn a_link_params_key_is_offered_the_routes_parameters() {
    for link in [
        "$u = Core\\Router::url(Posts::show, ['<|>']);",
        "$u = Core\\Router::url(Posts::show, ['id' => 1, 's<|>' => 'old']);",
        "$u = Core\\Router::url(params: ['<|>' => 1], route: Posts::show);",
    ] {
        let source = routed(link);
        let items = offered_with_routes(&source);
        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["id", "sort"], "{link}");
        assert_eq!(named(&items, "id").detail.as_deref(), Some("uint (path)"));
        assert_eq!(
            named(&items, "sort").detail.as_deref(),
            Some("tainted string (query, optional)")
        );
    }
    let items = offered_with_routes(&routed(
        "$u = Core\\Router::url(Posts::show, ['id' => '<|>']);",
    ));
    assert!(items.iter().all(|item| item.label != "id"));
}

/// The route argument of a link and of `Match::is` is offered every method
/// that carries a `#[Route]`, ranked before anything else, and the `$params`
/// argument of the same link is offered none of them.
#[test]
fn a_links_route_argument_is_offered_the_routed_methods_first() {
    for link in [
        "$u = Core\\Router::url(<|>);",
        "$u = Core\\Router::url(Po<|>);",
        "$u = Core\\Router::urlAbsolute(params: [], route: <|>);",
        "class Menu { public function here(): string { return Core\\Router::url(<|>); } }",
        "class Menu { public function here(Core\\Router\\Match $m): bool { return $m->is(<|>); } }",
    ] {
        let items = offered_with_routes(&routed(link));
        let mut routed: Vec<&CompletionItem> = items
            .iter()
            .filter(|item| item.kind == Some(CompletionItemKind::METHOD))
            .collect();
        routed.sort_by(|left, right| left.sort_text.cmp(&right.sort_text));
        let labels: Vec<&str> = routed.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Posts::about", "Posts::list", "Posts::show"],
            "{link}"
        );
        assert_eq!(
            named(&items, "Posts::show").detail.as_deref(),
            Some("GET /posts/{id}")
        );
        let first = items
            .iter()
            .min_by(|left, right| left.sort_text.cmp(&right.sort_text))
            .expect("the position offers something");
        assert_eq!(first.kind, Some(CompletionItemKind::METHOD), "{link}");
    }
    let items = offered_with_routes(&routed("$u = Core\\Router::url(Posts::show, <|>);"));
    assert!(items.iter().all(|item| item.label != "Posts::show"));
}

/// A program with two `static` routes and a method whose second and third
/// parameters take a route and its parameters, with `call` written at the
/// [`CURSOR`]. The route parameter is not the first one, so an answer that
/// read the link's fixed positions would miss it.
fn targeted(call: &str) -> String {
    format!(
        "<?nvs\nclass Posts {{\n\
         #[Core\\Route(path: \"/posts\", method: Core\\Http\\Method::Get)]\n\
         #[Core\\Access(allow: Core\\Audience::Public)]\n\
         public static function list(): string {{ return \"list\"; }}\n\
         #[Core\\Route(path: \"/posts/{{id}}\", method: Core\\Http\\Method::Get)]\n\
         #[Core\\Access(allow: Core\\Audience::Public)]\n\
         public static function show(uint $id, #[Core\\Query] tainted string $sort = \"new\"): string {{ return \"post\"; }}\n\
         }}\n\
         class Menu {{\n\
         public static function entry(string $label, #[Core\\Router\\Target] callable $route, \
         #[Core\\Router\\Params] array $params): string {{ return $label; }}\n\
         }}\n{call}"
    )
}

/// A key of the `Params` argument of a method that takes a route is offered
/// the parameters of the route its `Target` argument names, as a link's key
/// is, and a value in the same array is offered none of them.
#[test]
fn a_route_params_key_is_offered_the_routes_parameters() {
    for call in [
        "$e = Menu::entry('Post', Posts::show, ['<|>']);",
        "$e = Menu::entry('Post', Posts::show, ['id' => 1, 's<|>' => 'old']);",
        "$e = Menu::entry(params: ['<|>' => 1], route: Posts::show, label: 'Post');",
    ] {
        let items = offered_with_routes(&targeted(call));
        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["id", "sort"], "{call}");
        assert_eq!(named(&items, "id").detail.as_deref(), Some("uint (path)"));
    }
    let items = offered_with_routes(&targeted(
        "$e = Menu::entry('Post', Posts::show, ['id' => '<|>']);",
    ));
    assert!(items.iter().all(|item| item.label != "id"));
}

/// The `Target` argument of a method that takes a route is offered every
/// method that carries a `#[Route]` first, as a link's route argument is, and
/// the arguments before and after it are offered none of them first.
#[test]
fn a_route_target_argument_is_offered_the_routed_methods_first() {
    for call in [
        "$e = Menu::entry('Post', <|>);",
        "$e = Menu::entry('Post', Po<|>);",
        "$e = Menu::entry(params: [], route: <|>);",
    ] {
        let items = offered_with_routes(&targeted(call));
        let mut routed: Vec<&CompletionItem> = items
            .iter()
            .filter(|item| item.kind == Some(CompletionItemKind::METHOD))
            .collect();
        routed.sort_by(|left, right| left.sort_text.cmp(&right.sort_text));
        let labels: Vec<&str> = routed.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["Posts::list", "Posts::show"], "{call}");
        let first = items
            .iter()
            .min_by(|left, right| left.sort_text.cmp(&right.sort_text))
            .expect("the position offers something");
        assert_eq!(first.kind, Some(CompletionItemKind::METHOD), "{call}");
    }
    for call in [
        "$e = Menu::entry(<|>);",
        "$e = Menu::entry('Post', Posts::show, <|>);",
    ] {
        let items = offered_with_routes(&targeted(call));
        assert!(
            items.iter().all(|item| item.label != "Posts::show"),
            "{call}"
        );
    }
}

/// A field name in the `{…}` bag `Core\Html::later` takes is offered the
/// member's options, and accepting one writes its name and `: ` over what was
/// typed. A field's value is offered none of them.
#[test]
fn completion_offers_the_options_of_later() {
    let call = "<?nvs\n$m = Core\\Html::later(fn(): void => print('x'), ";
    for (bag, typed) in [
        ("{<|>});", ""),
        ("{pl<|>});", "pl"),
        ("{deadline: 2s, <|>});", ""),
        ("{error: html`<p>no</p>`,\n  pla<|>});", "pla"),
    ] {
        let items = offered(&format!("{call}{bag}"));
        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["deadline", "error", "placeholder"], "{bag}");
        let Some(CompletionTextEdit::Edit(edit)) = &named(&items, "placeholder").text_edit else {
            panic!("an option replaces what was typed: {bag}");
        };
        assert_eq!(edit.new_text, "placeholder: ");
        assert_eq!(
            (edit.range.end.character - edit.range.start.character) as usize,
            typed.len(),
            "{bag}"
        );
    }
    let items = offered(&format!("{call}{{placeholder: pl<|>}});"));
    assert!(items.iter().all(|item| item.label != "placeholder"));
}

/// The operand of `as class<T>` is offered every class and interface the
/// program's `autoload` map can load that is a `T`, and not only the ones the
/// program already loads: the compiler loads the class a literal names.
///
/// `Shop\Animal` is loaded, because the type names it, and every other file is
/// only on disk. `Shop\Puppy` is an `Animal` through `Shop\Dog`, which is not
/// loaded either, and `Shop\Wild\Wolf` names `Animal` through a `use` line.
/// `Shop\Rock` is not an `Animal`, so it is not offered.
#[test]
fn completion_in_a_written_class_name_offers_every_class_autoload_can_load() {
    let root = nvs_repo::scratch("lsp-completion-written-class-name");
    let fixtures = [
        (
            "src/Animal.nvs",
            "<?nvs\nnamespace Shop;\ninterface Animal { }\n",
        ),
        (
            "src/Dog.nvs",
            "<?nvs\nnamespace Shop;\nclass Dog implements Animal { }\n",
        ),
        (
            "src/Puppy.nvs",
            "<?nvs\nnamespace Shop;\nclass Puppy extends Dog { }\n",
        ),
        (
            "src/Pet.nvs",
            "<?nvs\nnamespace Shop;\ninterface Pet extends Animal { }\n",
        ),
        ("src/Rock.nvs", "<?nvs\nnamespace Shop;\nclass Rock { }\n"),
        (
            "src/Wild/Wolf.nvs",
            "<?nvs\nnamespace Shop\\Wild;\nuse Shop\\Animal;\nclass Wolf implements Animal { }\n",
        ),
    ];
    std::fs::create_dir_all(root.join("src/Wild")).expect("a scratch directory");
    for (name, text) in fixtures {
        std::fs::write(root.join(name), text).expect("a writable scratch file");
    }
    let source = "<?nvs\nautoload('src', {prefix: 'Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n$c = 'Sh<|>' as class<Shop\\Animal>;";
    let items = offered_in(&root.join("main.nvs"), EDITOR, source);

    for (label, kind) in [
        ("Shop\\Animal", CompletionItemKind::INTERFACE),
        ("Shop\\Dog", CompletionItemKind::CLASS),
        ("Shop\\Puppy", CompletionItemKind::CLASS),
        ("Shop\\Pet", CompletionItemKind::INTERFACE),
        ("Shop\\Wild\\Wolf", CompletionItemKind::CLASS),
    ] {
        assert_eq!(named(&items, label).kind, Some(kind), "{label}");
    }
    assert!(
        items.iter().all(|item| item.label != "Shop\\Rock"),
        "a class that is not an `Animal` is not offered"
    );
}

/// A directory in a written path replaces only the segment being written,
/// writes a `/` after its name, and opens the list again for the next segment.
#[test]
fn a_path_item_replaces_the_segment_being_written() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("nvs-path-case.nvs");
    let items = offered_in(&here, EDITOR, "<?nvs\nrequire '../nvs-l<|>';");
    let directory = named(&items, "nvs-lsp/");
    let segment = Range {
        start: Position {
            line: 1,
            character: 12,
        },
        end: Position {
            line: 1,
            character: 17,
        },
    };
    assert_eq!(
        directory.text_edit,
        Some(CompletionTextEdit::Edit(TextEdit {
            range: segment,
            new_text: "nvs-lsp/".to_owned(),
        }))
    );
    assert_eq!(
        directory
            .command
            .as_ref()
            .map(|command| command.command.as_str()),
        Some(Client::SUGGEST)
    );

    // The crate's directory holds `Cargo.toml` beside `src` and `tests`, and a
    // root names a directory, so the file is not offered.
    let items = offered_in(
        &here,
        EDITOR,
        "<?nvs\nautoload('sr<|>', {prefix: 'App', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});",
    );
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(
        labels,
        ["src/", "tests/"],
        "a root offers directories alone"
    );
}

/// A literal at a path parameter is offered every file as well as each
/// directory, and an absolute one lists the directory it names whatever
/// directory the document sits in.
#[test]
fn a_path_argument_offers_every_file_and_an_absolute_one_completes_from_itself() {
    let crate_dir = env!("CARGO_MANIFEST_DIR").replace('\\', "/");
    let dir = nvs_repo::scratch("lsp-path-argument");
    let elsewhere = dir.join("case.nvs");
    let source = format!("<?nvs\necho Core\\IO::read('{crate_dir}/<|>');");
    let items = offered_in(&elsewhere, EDITOR, &source);
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert!(
        labels.contains(&"Cargo.toml") && labels.contains(&"src/"),
        "an absolute literal lists the directory it names, files included: {labels:?}"
    );

    // The same text at a parameter that is not a path is a string like any
    // other, and no entry of the directory is offered.
    let source = format!("<?nvs\necho Core\\Str::length('{crate_dir}/<|>');");
    let items = offered_in(&elsewhere, EDITOR, &source);
    assert!(
        items.iter().all(|item| item.label != "Cargo.toml"),
        "a plain parameter offers no file"
    );
}

/// `'`, `"` and `/` raise a request inside a literal at a path or class-name
/// parameter, and inside one at a plain parameter they do not.
#[test]
fn a_quote_or_slash_at_a_marked_parameter_is_answered() {
    for (source, answered) in [
        ("<?nvs\necho Core\\IO::read('<|>');", true),
        ("<?nvs\necho Core\\IO::read(\"<|>\");", true),
        ("<?nvs\necho Core\\IO::read('data/<|>');", true),
        ("<?nvs\n$info = Core\\Reflect::forClass('<|>');", true),
        ("<?nvs\necho Core\\Str::length('<|>');", false),
        ("<?nvs\necho Core\\Str::length('data/<|>');", false),
    ] {
        let cursor = source.find(CURSOR).expect("a cursor is written");
        let text = source.replacen(CURSOR, "", 1);
        let dir = nvs_repo::scratch("lsp-completion-trigger-argument");
        let uri = uri_of(&dir.join("case.nvs")).expect("a scratch path is UTF-8");
        let mut documents = Documents::new();
        documents.open(uri.clone(), 1, text);
        let analysis = analyse(&documents, &uri).expect("an open document analyses");
        let at = u32::try_from(cursor).expect("a test document is short");
        assert_eq!(
            completion::continues_a_trigger(&analysis, &CompletionFiles::default(), at),
            answered,
            "`{source}`"
        );
    }
}

#[test]
fn a_core_class_is_offered_by_its_short_name_and_accepting_it_writes_the_use_line() {
    let items = offered("<?nvs\nStr");
    let item = named(&items, "Str");
    assert_eq!(item.detail.as_deref(), Some(r"Core\Str"));
    assert_eq!(
        item.filter_text.as_deref(),
        Some(r"Str Core\Str"),
        "both spellings find it, and so do the initials across the separator"
    );
    assert_eq!(
        item.additional_text_edits,
        Some(vec![TextEdit {
            range: at(0, 5),
            new_text: "\nuse Core\\Str;".to_owned(),
        }]),
        "with no `use` and no namespace, the line goes after the open tag"
    );
    assert_eq!(item.insert_text, None, "the label is what is inserted");
}

#[test]
fn the_use_line_joins_the_imports_the_file_already_has() {
    let items = offered("<?nvs\nnamespace App;\n\nuse Core\\Arr;\n\nStr");
    assert_eq!(
        named(&items, "Str").additional_text_edits,
        Some(vec![TextEdit {
            range: at(3, 13),
            new_text: "\nuse Core\\Str;".to_owned(),
        }])
    );
    let imported = named(&items, "Arr");
    assert_eq!(
        imported.additional_text_edits, None,
        "a name already imported is written and nothing else is edited"
    );
    let after_namespace = offered("<?nvs\nnamespace App;\nStr");
    assert_eq!(
        named(&after_namespace, "Str").additional_text_edits,
        Some(vec![TextEdit {
            range: at(1, 14),
            new_text: "\n\nuse Core\\Str;".to_owned(),
        }]),
        "with no `use` yet, the line starts a group of its own under the namespace"
    );
}

#[test]
fn a_type_this_file_writes_qualified_is_offered_qualified_without_a_use_line() {
    let items = offered(
        "<?nvs\nnamespace Shop;\n\nuse Shop\\Blueprint;\n\nfunction f(): void {\n    \
         array<int> $a = Core\\Arr::map([1], fn(int $n): int => $n);\n    Arr<|>\n}\n",
    );
    let item = named(&items, r"Core\Arr");
    assert_eq!(
        item.additional_text_edits, None,
        "the line above writes `Core\\Arr`, so a `use` line would mix two spellings"
    );
    assert_eq!(item.filter_text.as_deref(), Some(r"Arr Core\Arr"));
    assert!(
        items.iter().all(|item| item.label != "Arr"),
        "the short name is not offered beside the qualified one"
    );
    assert_eq!(
        named(&items, r"Core\Arr::Order").additional_text_edits,
        None,
        "an enum declared inside `Core\\Arr` keeps the spelling of its owner"
    );
    let other = named(&items, "Str");
    assert!(
        other.additional_text_edits.is_some(),
        "a type this file does not write yet still gets its `use` line"
    );
}

#[test]
fn a_short_name_this_file_already_uses_is_offered_qualified_instead() {
    let items = offered("<?nvs\nnamespace App;\nclass Str {}\nS");
    assert_eq!(named(&items, "Str").detail.as_deref(), Some(r"App\Str"));
    let core = named(&items, r"Core\Str");
    assert_eq!(
        core.additional_text_edits, None,
        "importing `Core\\Str` here would take the name `App\\Str` answers to"
    );
}

#[test]
fn after_use_every_type_is_its_qualified_name_and_no_word_is_offered() {
    let items = offered("<?nvs\nuse C");
    let item = named(&items, r"Core\Str");
    assert_eq!(item.additional_text_edits, None);
    assert!(
        items.iter().all(|item| item.label != "class"),
        "a `use` declaration takes a name and no reserved word"
    );
}

#[test]
fn a_tie_is_broken_by_what_this_file_already_reaches() {
    let items = offered("<?nvs\nnamespace App;\nuse Core\\Arr;\nclass Cart {}\nvar $total = 1;\n");
    let tier = |label: &str| {
        named(&items, label)
            .sort_text
            .as_deref()
            .and_then(|text| text.chars().next())
            .expect("a bare position ranks every item")
    };
    let order = [
        tier("$total"),
        tier("Arr"),
        tier("Cart"),
        tier("Str"),
        tier("class"),
    ];
    let mut sorted = order;
    sorted.sort_unstable();
    assert_eq!(
        order, sorted,
        "a local, an import, this namespace's own type, the rest of `Core`, then a word"
    );
    assert!(order.windows(2).all(|pair| pair[0] != pair[1]));
}

/// Two classes, an interface and an enum, which is every kind `new` is asked
/// about.
const TYPES: &str = "<?nvs
interface Shape {}
enum Colour { case Red; }
abstract class Base { public function constructor(int $sides) {} }
class Square extends Base {}
class Point { public function constructor() {} }
class Origin extends Point {}
";

#[test]
fn a_type_in_an_expression_writes_its_scope_and_opens_the_list_again() {
    for written in [
        "var $a = ",
        "echo ",
        "return ",
        "foo(",
        "foo(1, ",
        "var $a = [",
        "var $a = $b ?? ",
        "var $a = $b ? ",
        "var $a = 1 | ",
        "if (",
    ] {
        let items = offered_to(EDITOR, &format!("{TYPES}{written}"));
        for label in ["Square", "Shape", "Colour", "Str"] {
            assert_eq!(
                accepting(&items, label),
                (format!("{label}::"), Some(Client::SUGGEST.to_owned())),
                "`{written}` is followed by a value, and `{label}` there is a receiver"
            );
        }
    }
}

#[test]
fn a_type_is_written_alone_where_a_type_or_a_statement_may_start() {
    for written in [
        "",
        "?",
        "tainted ",
        "function f(",
        "function f(int $a, ",
        "function f(?",
        "function f(int|",
        "function f(tainted ",
        "function f(): ",
        "function f(int $a): ?",
        "function f<T>(",
        "var $f = fn(",
        "try {} catch (",
        "class A extends ",
        "class A implements Shape, ",
        "var $a = $b is ",
        "var $a = $b as ?",
        "var $a = 1 < ",
        "class ",
    ] {
        let items = offered_to(EDITOR, &format!("{TYPES}{written}"));
        assert_eq!(
            accepting(&items, "Square"),
            ("Square".to_owned(), None),
            "`{written}` may be followed by a type, so the name is the whole of it"
        );
    }

    // Only an attribute declaration may follow `#[`, so no class is offered there.
    let items = offered_to(EDITOR, &format!("{TYPES}#["));
    assert!(
        items.iter().all(|item| item.label != "Square"),
        "a class is offered at `#[`"
    );
}

#[test]
fn a_written_type_is_offered_types_and_no_word_or_variable() {
    let items = offered_to(
        EDITOR,
        &format!("{TYPES}var $total = 1;\nfunction f(int $a, "),
    );
    assert!(items.iter().any(|item| item.label == "Square"));
    assert!(
        items
            .iter()
            .all(|item| item.label != "match" && item.label != "$total"),
        "a parameter's type is neither an expression nor a variable"
    );
}

#[test]
fn new_offers_what_it_compiles_on_and_writes_the_call() {
    let items = offered_to(EDITOR, &format!("{TYPES}var $a = new "));
    for refused in ["Shape", "Colour", "Base", "Str"] {
        assert!(
            items.iter().all(|item| item.label != refused),
            "`new {refused}` does not compile"
        );
    }
    for (label, written) in [
        ("Square", "Square($0)"),
        ("Point", "Point()"),
        ("Origin", "Origin()"),
    ] {
        assert_eq!(
            named(&items, label).insert_text.as_deref(),
            Some(written),
            "the cursor is inside the parentheses only where an argument goes"
        );
    }
    let square = named(&items, "Square");
    assert_eq!(square.insert_text_format, Some(InsertTextFormat::SNIPPET));
    assert_eq!(
        square
            .command
            .as_ref()
            .map(|command| command.command.as_str()),
        Some(Client::PARAMETER_HINTS)
    );
    let point = named(&items, "Point");
    assert_eq!(point.insert_text_format, None);
    assert_eq!(point.command, None);
    let (constructed, _) = nvs_stdlib::registry::CONSTRUCTORS[0];
    let short = constructed
        .rsplit('\\')
        .next()
        .expect("a name has a last segment");
    assert_eq!(
        named(&items, short)
            .additional_text_edits
            .as_ref()
            .map(Vec::len),
        Some(1),
        "a `Core` class with a constructor is offered, and still imports itself"
    );
}

#[test]
fn a_qualified_name_in_a_snippet_keeps_its_separators() {
    let source = "<?nvs\nnamespace App;\nclass Str { public function constructor(int $a) {} }\n";
    let items = offered_to(EDITOR, &format!("{source}var $a = new App\\"));
    assert_eq!(
        named(&items, "Str").insert_text.as_deref(),
        Some("Str($0)"),
        "after a separator the label is the rest of the name"
    );
    let items = offered_to(
        EDITOR,
        &format!("{source}namespace Other;\nclass Str {{}}\nvar $a = new S"),
    );
    assert_eq!(
        named(&items, r"App\Str").insert_text.as_deref(),
        Some(r"App\\Str($0)"),
        "a snippet reads a lone `\\` as an escape"
    );
}

#[test]
fn a_class_word_is_a_receiver_inside_an_expression_and_a_call_after_new() {
    let inside = |written: &str| {
        offered_to(
            EDITOR,
            &format!(
                "{TYPES}class Last extends Point {{ public function f() {{ {written}{CURSOR} }} }}"
            ),
        )
    };
    let items = inside("return ");
    for word in ["self", "static", "parent"] {
        assert_eq!(
            accepting(&items, word),
            (format!("{word}::"), Some(Client::SUGGEST.to_owned()))
        );
    }
    let items = inside("");
    assert_eq!(accepting(&items, "static"), ("static".to_owned(), None));
    assert_eq!(accepting(&items, "self"), ("self".to_owned(), None));
    assert_eq!(
        accepting(&items, "parent"),
        ("parent::".to_owned(), Some(Client::SUGGEST.to_owned())),
        "`parent` opens no statement of its own"
    );
    let items = inside("return new ");
    assert_eq!(
        named(&items, "static").insert_text.as_deref(),
        Some("static($0)")
    );
}

#[test]
fn what_already_follows_the_cursor_is_not_written_twice() {
    let items = offered_to(EDITOR, &format!("{TYPES}var $a = new Squ{CURSOR} (4);"));
    assert_eq!(accepting(&items, "Square"), ("Square".to_owned(), None));
    let items = offered_to(EDITOR, &format!("{TYPES}var $a = new Squ{CURSOR}are(4);"));
    assert_eq!(
        accepting(&items, "Square"),
        ("Square".to_owned(), None),
        "the rest of the name the cursor is inside is read past"
    );
}

#[test]
fn a_client_that_named_nothing_gets_plain_text_and_no_command() {
    let items = offered(&format!("{TYPES}var $a = "));
    assert_eq!(accepting(&items, "Square"), ("Square::".to_owned(), None));
    let items = offered(&format!("{TYPES}var $a = new "));
    let square = named(&items, "Square");
    assert_eq!(square.insert_text.as_deref(), Some("Square()"));
    assert_eq!(square.insert_text_format, None);
    assert_eq!(square.command, None);
}

#[test]
fn a_variable_replaces_the_dollar_already_typed() {
    for (source, start) in [
        ("<?nvs\nvar $foo = 1;\n$", 0),
        ("<?nvs\nvar $foo = 1;\n$f", 0),
        ("<?nvs\nvar $foo = 1;\nif ($", 4),
    ] {
        let items = offered(source);
        assert_eq!(items.len(), 1, "after `$` only a variable is offered");
        let end =
            u32::try_from(source.lines().last().expect("a last line").len()).expect("a short line");
        assert_eq!(
            items[0].text_edit,
            Some(CompletionTextEdit::Edit(TextEdit {
                range: Range {
                    start: Position {
                        line: 2,
                        character: start,
                    },
                    end: Position {
                        line: 2,
                        character: end,
                    },
                },
                new_text: "$foo".to_owned(),
            })),
            "`{source}`: the `$` is replaced, so accepting never writes `$$foo`"
        );
    }
}

#[test]
fn a_trigger_character_is_answered_only_where_it_finished_a_spelling() {
    for source in [
        "<?nvs\n$u->",
        "<?nvs\nCore\\Str::",
        "<?nvs\nCore\\",
        "<?nvs\n$",
        "<p>\n<?",
    ] {
        assert!(
            triggered(source),
            "`{source}` ends a spelling a list follows"
        );
    }
    for source in [
        "<?nvs\nCore\\Str:",
        "<?nvs\nvar $b = $a >",
        "<?nvs\nvar $b = $a ?",
        "<?nvs\nvar $b = $a ? 1 :",
    ] {
        assert!(!triggered(source), "`{source}` ends in an operator");
    }
}

#[test]
fn a_half_written_open_tag_is_not_reported_as_html() {
    let source = "<p>one</p>\n<?\n<p>two</p>\n";
    let mut map = SourceMap::new();
    let id = map.add("regions.nvs", source);
    let found = regions::for_source(map.file(id), PositionEncoding::Utf8);
    let ranges: Vec<(u32, u32, u32, u32)> = found
        .iter()
        .map(|region| {
            let range = region.range;
            (
                range.start.line,
                range.start.character,
                range.end.line,
                range.end.character,
            )
        })
        .collect();
    assert_eq!(
        ranges,
        [(0, 0, 1, 0), (2, 0, 3, 0)],
        "the run is cut around `<?` and the character after it, so a cursor \
         still typing the tag is in no region a client forwards"
    );
    let xml = "<?xml version=\"1.0\"?>\n<p>one</p>\n";
    let id = map.add("xml.nvs", xml);
    assert_eq!(
        regions::for_source(map.file(id), PositionEncoding::Utf8).len(),
        1,
        "a processing instruction is markup's own and is not cut"
    );
}

/// A class with a `///` run above it and above one of its members, for the
/// rows and the cards below.
const DOCUMENTED: &str = "<?nvs\n/// A person who can be greeted.\nclass User {\n    public const int LIMIT = 10;\n    public string $name;\n    /// Greets `$to`.\n    public function greet(string $to): string { return $to; }\n    public function ping(): void {}\n}\nvar $u = new User();\n";

#[test]
fn a_method_is_accepted_as_a_call() {
    let items = offered_to(EDITOR, &format!("{DOCUMENTED}$u->"));
    assert_eq!(
        accepting(&items, "greet"),
        (
            "greet($0)".to_owned(),
            Some(Client::PARAMETER_HINTS.to_owned())
        ),
        "a method with a parameter leaves the cursor inside, with signature help open"
    );
    assert_eq!(
        named(&items, "greet").insert_text_format,
        Some(InsertTextFormat::SNIPPET)
    );
    assert_eq!(
        accepting(&items, "ping"),
        ("ping()".to_owned(), None),
        "a method with no parameter is written whole"
    );
    assert_eq!(
        accepting(&items, "name"),
        ("name".to_owned(), None),
        "a property is not a call"
    );
    let plain = offered(&format!("{DOCUMENTED}$u->"));
    assert_eq!(
        accepting(&plain, "greet"),
        ("greet()".to_owned(), None),
        "a client without snippets gets the parentheses as text"
    );
    let written = offered_to(EDITOR, &format!("{DOCUMENTED}$u->gre{CURSOR}()"));
    assert_eq!(
        accepting(&written, "greet"),
        ("greet".to_owned(), None),
        "a `(` already written is not written twice"
    );
    let core = offered_to(EDITOR, "<?nvs\nCore\\Str::");
    assert_eq!(accepting(&core, "length").0, "length($0)");
}

#[test]
fn a_row_writes_the_signature_after_the_name_and_the_type_at_the_right() {
    let items = offered(&format!("{DOCUMENTED}$u->"));
    let greet = named(&items, "greet");
    let details = greet
        .label_details
        .as_ref()
        .expect("a method carries label details");
    assert_eq!(details.detail.as_deref(), Some("(string $to)"));
    assert_eq!(details.description.as_deref(), Some("string"));
    assert_eq!(
        greet.detail.as_deref(),
        Some("User::greet(string $to): string"),
        "the detail is the qualified signature a client heads the card with"
    );
    let name = named(&items, "name")
        .label_details
        .as_ref()
        .expect("a property carries label details");
    assert_eq!(
        (name.detail.as_deref(), name.description.as_deref()),
        (None, Some("string"))
    );
    let statics = offered(&format!("{DOCUMENTED}User::"));
    let limit = named(&statics, "LIMIT")
        .label_details
        .as_ref()
        .expect("a constant carries label details");
    assert_eq!(
        (limit.detail.as_deref(), limit.description.as_deref()),
        (Some(" = 10"), Some("int"))
    );
    let types = offered("<?nvs\nSt");
    let str = named(&types, "Str");
    assert_eq!(
        str.label_details
            .as_ref()
            .and_then(|details| details.detail.as_deref()),
        Some(" [Core]"),
        "a type offered by a short name says where it is declared"
    );
    assert_eq!(str.detail.as_deref(), Some(r"Core\Str"));
}

/// The card `completionItem/resolve` fills in for the item labelled `label`
/// at the [`CURSOR`] in `source`, or at its end.
fn card_of(source: &str, label: &str) -> Option<String> {
    let cursor = source.find(CURSOR).unwrap_or(source.len());
    let source = source.replacen(CURSOR, "", 1);
    let dir = nvs_repo::scratch("lsp-completion-card");
    let uri = uri_of(&dir.join("case.nvs")).expect("a scratch path is UTF-8");
    let mut documents = Documents::new();
    documents.open(uri.clone(), 1, source);
    let analysis = analyse(&documents, &uri).expect("an open document analyses");
    let index = SymbolIndex::build(&documents, CheckScope::Open, None);
    let at = u32::try_from(cursor).expect("a test document is short");
    let items = card::keyed_to(
        completion::at(
            &analysis,
            &documents,
            &index,
            &CompletionFiles::default(),
            at,
            Client::default(),
            PositionEncoding::Utf8,
        ),
        &uri,
    );
    let item = card::resolve(&documents, named(&items, label).clone());
    match item.documentation {
        Some(Documentation::MarkupContent(content)) => Some(content.value),
        Some(Documentation::String(text)) => Some(text),
        None => None,
    }
}

#[test]
fn a_list_carries_keys_and_resolving_an_item_reads_its_card() {
    let list = offered(&format!("{DOCUMENTED}$u->"));
    assert!(
        list.iter().all(|item| item.documentation.is_none()),
        "no card travels with the list"
    );
    assert_eq!(
        card_of(&format!("{DOCUMENTED}$u->"), "greet").as_deref(),
        Some("Greets `$to`."),
        "a member's `///` run is its card"
    );
    assert_eq!(
        card_of(&format!("{DOCUMENTED}$u->"), "ping"),
        None,
        "a member nobody documented resolves to no card"
    );
    assert_eq!(
        card_of(&format!("{DOCUMENTED}Us"), "User").as_deref(),
        Some("A person who can be greeted."),
        "a type's `///` run is its card"
    );
    let length = registry::class(r"Core\Str")
        .and_then(|class| class.members().find(|row| row.name == "length"))
        .and_then(|row| row.doc)
        .expect("Core\\Str::length carries a card");
    let card = card_of("<?nvs\nCore\\Str::", "length")
        .expect("a `Core` member resolves to its reference card");
    assert!(
        card.starts_with(length.short),
        "the card opens with the row's `short`"
    );
    let order = registry::core_enum(r"Core\Arr::Order")
        .and_then(|core| core.doc)
        .expect("Core\\Arr::Order carries a card");
    let asc = order
        .cases
        .iter()
        .find(|case| case.name == "Asc")
        .map_or(order.short, |case| case.desc);
    assert_eq!(
        card_of("<?nvs\nCore\\Arr::Order::", "Asc").as_deref(),
        Some(asc),
        "a case resolves to its own line, or its enum's"
    );
}

/// The labels offered at the end of `source`, in the order they are sent.
fn labels(source: &str) -> Vec<String> {
    offered_to(EDITOR, source)
        .into_iter()
        .map(|item| item.label)
        .collect()
}

/// A class whose members a `@see` target reaches: one of each kind the tag
/// resolves.
const SEEN: &str = "<?nvs
class Shop {
    public static int $count = 0;
    public string $name = '';
    const LIMIT = 3;
    public function total(int $a): int { return $a; }
";

/// A comment offers nothing, and the `@` of a doc comment's tag above a
/// property offers the two tags a property takes, each writing the space after
/// it and opening the list again.
#[test]
fn a_comment_offers_nothing_but_the_tags_of_a_doc_line() {
    for source in [
        "<?nvs\nclass A {\n    // ab",
        "<?nvs\nclass A {\n    # ab",
        "<?nvs\nclass A {\n    /// some prose",
        "<?nvs\nclass A {\n    /// mail me@",
        "<?nvs\nclass A {\n    // @",
        "<?nvs\nclass A {\n    /* still open",
        "<?nvs\nclass A {\n    /// @see Shop and more",
        "<?nvs\nclass A {\n    /// @param ",
    ] {
        assert_eq!(labels(source), Vec::<String>::new(), "`{source}`");
    }
    for written in ["@", "@s", "@ex"] {
        let source =
            format!("<?nvs\nclass A {{\n    /// {written}<|>\n    public int $x = 1;\n}}\n");
        let items = offered_to(EDITOR, &source);
        let names: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(names, ["@example", "@see"], "`{written}`");
        let see = named(&items, "@see");
        let column = u32::try_from(8 + written.len()).expect("a short line");
        assert_eq!(
            see.text_edit,
            Some(CompletionTextEdit::Edit(TextEdit {
                range: Range {
                    start: Position {
                        line: 2,
                        character: 8,
                    },
                    end: Position {
                        line: 2,
                        character: column,
                    },
                },
                new_text: "@see ".to_owned(),
            })),
            "`{written}` is replaced by the whole tag"
        );
        assert_eq!(
            see.command.as_ref().map(|command| command.command.as_str()),
            Some(Client::SUGGEST)
        );
    }
}

/// The `@` of a doc comment's tag offers only the tags the declaration under
/// it takes: every tag above a method that returns a value, no `@return` above
/// a `void` one, and all five above a run attached to nothing yet.
#[test]
fn a_doc_tag_is_offered_only_where_the_declaration_takes_it() {
    let above = |declaration: &str| {
        labels(&format!(
            "<?nvs\nclass A {{\n    /// @<|>\n    {declaration}\n}}\n"
        ))
    };
    let all = ["@example", "@param", "@return", "@see", "@throws"];
    assert_eq!(
        above("public function total(int $a): int { return $a; }"),
        all
    );
    assert_eq!(
        above("public function clear(int $a): void {}"),
        ["@example", "@param", "@see", "@throws"]
    );
    assert_eq!(
        above("public function constructor(int $a) {}"),
        ["@example", "@param", "@see", "@throws"]
    );
    assert_eq!(labels("<?nvs\nclass A {\n    /// @"), all);
}

/// An `@param` target is offered the parameters no other `@param` documents,
/// each writing `$name` and the space before its sentence, and an `@throws`
/// target the classes that are a `Throwable`.
#[test]
fn a_param_and_a_throws_are_offered_their_targets() {
    let source = "<?nvs
class Declined extends RuntimeError {}
class Shop {
    /// Charges a card.
    ///
    /// @param $card the card
    /// @param <|>
    public function charge(int $cents, string $card, bool $retry): int { return $cents; }
}
";
    let items = offered_to(EDITOR, source);
    let names: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(names, ["$cents", "$retry"]);
    let cents = named(&items, "$cents");
    assert_eq!(cents.sort_text.as_deref(), Some("0"));
    assert!(
        matches!(&cents.text_edit, Some(CompletionTextEdit::Edit(edit)) if edit.new_text == "$cents "),
        "{:?}",
        cents.text_edit
    );

    let thrown = labels(&source.replace("@param <|>", "@throws <|>"));
    assert!(thrown.iter().any(|name| name == "Declined"), "{thrown:?}");
    assert!(
        thrown.iter().any(|name| name == "RuntimeError"),
        "{thrown:?}"
    );
    assert!(!thrown.iter().any(|name| name == "Shop"), "{thrown:?}");
}

/// A `@see` target is offered the types in reach, and after `Class::` every
/// member of that class as a plain name.
#[test]
fn a_see_target_offers_types_and_then_every_member() {
    let types = labels(&format!("{TYPES}{SEEN}    /// @see Squ"));
    assert!(types.iter().any(|label| label == "Square"), "{types:?}");
    assert!(
        types
            .iter()
            .all(|label| label != "abstract" && label != "function"),
        "a target is no member's first word: {types:?}"
    );

    for owner in ["Shop", "self", "static"] {
        let source =
            format!("{SEEN}    /// @see {owner}::<|>\n    public function f(): void {{}}\n}}");
        let items = offered_to(EDITOR, &source);
        let names: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        for member in ["total", "LIMIT", "$count", "name"] {
            assert!(names.contains(&member), "`{owner}::{member}` in {names:?}");
            let item = named(&items, member);
            assert_eq!(item.insert_text, None, "`{owner}::{member}` calls nothing");
            assert_eq!(item.command, None);
        }
    }

    let core = labels("<?nvs\n/// @see Core\\Str::");
    assert!(core.iter().any(|label| label == "length"), "{core:?}");
}

/// A `@see` target is written without a `use` line, because the tag does not
/// count as a use of an import.
#[test]
fn a_see_target_adds_no_use_line() {
    let items = offered_to(EDITOR, "<?nvs\nnamespace App;\n/// @see Str");
    let str_class = named(&items, "Core\\Str");
    assert_eq!(str_class.additional_text_edits, None);
}

/// An `@example` path is offered from the file's own directory, the way a
/// `require` path is.
#[test]
fn an_example_path_is_offered_from_the_files_directory() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("nvs-doc-case.nvs");
    let items = offered_in(&here, EDITOR, "<?nvs\n/// @example te<|>\nclass A {}");
    let tests = named(&items, "tests/");
    assert_eq!(
        tests
            .command
            .as_ref()
            .map(|command| command.command.as_str()),
        Some(Client::SUGGEST)
    );
}

#[test]
fn an_at_sign_is_answered_only_where_it_opens_a_doc_tag() {
    assert!(triggered("<?nvs\n/// @"));
    assert!(triggered("<?nvs\nclass A {\n    ///   @"));
    for source in ["<?nvs\n/// mail me@", "<?nvs\n// @", "<?nvs\n$a = @"] {
        assert!(!triggered(source), "`{source}`");
    }
}

// covers: tools:editor/nvs-lsp
#[test]
fn an_attribute_declaration_word_writes_the_whole_declaration() {
    let header = "attribute ${1:Name} on ${2|class,method,property,parameter|} { $0 }";
    for source in ["<?nvs\n", "<?nvs\nclass Storable {\n    <|>\n}"] {
        let items = offered_to(EDITOR, source);
        assert_eq!(
            accepting(&items, "attribute"),
            (header.to_owned(), None),
            "{source}"
        );
        assert_eq!(
            accepting(&items, "repeatable"),
            (format!("repeatable {header}"), None),
            "{source}"
        );
        assert_eq!(
            named(&items, "attribute").insert_text_format,
            Some(InsertTextFormat::SNIPPET)
        );
        let plain = offered(source);
        assert_eq!(
            accepting(&plain, "attribute"),
            ("attribute".to_owned(), None),
            "a client without snippets gets the word"
        );
        assert_eq!(
            accepting(&plain, "repeatable"),
            ("repeatable".to_owned(), None)
        );
    }
}

/// A parent with one method that returns a value and one that returns
/// nothing, and a child whose body the [`CURSOR`] in `member` is written in.
fn overriding(member: &str) -> String {
    format!(
        "<?nvs\nnamespace Shop;\nclass Page\n{{\n    public function title(string $lang = 'en'): string\n    {{\n        return $lang;\n    }}\n\n    protected function build(int ...$sizes): void\n    {{\n    }}\n}}\n\nclass Report extends Page\n{{\n{member}\n}}\necho new Report()->title();"
    )
}

/// The edit the item labelled `label` makes, with the text a client filters
/// it by.
fn override_edit(items: &[CompletionItem], label: &str) -> (Option<String>, TextEdit) {
    let item = named(items, label);
    let Some(CompletionTextEdit::Edit(edit)) = item.text_edit.clone() else {
        panic!("`{label}` names the text it replaces");
    };
    (item.filter_text.clone(), edit)
}

/// Accepting an override writes the parent's whole signature and a body that
/// calls `parent::` with every parameter, returning what it returns, over the
/// name written so far.
#[test]
fn an_override_row_writes_the_whole_method_with_its_parent_call() {
    let items = offered(&overriding("    ti<|>"));
    assert_eq!(
        override_edit(&items, "title"),
        (
            Some("title".to_owned()),
            TextEdit {
                range: Range {
                    start: Position {
                        line: 16,
                        character: 4,
                    },
                    end: Position {
                        line: 16,
                        character: 6,
                    },
                },
                new_text: "public function title(string $lang = 'en'): string\n    {\n        return parent::title($lang);\n    }".to_owned(),
            }
        )
    );
    let (_, build) = override_edit(&items, "build");
    assert_eq!(
        build.new_text,
        "protected function build(int ...$sizes): void\n    {\n        parent::build(...$sizes);\n    }"
    );
}

/// The words written before the name are replaced too, so `public function`
/// is not written twice, and the row is filtered by everything it replaces.
#[test]
fn an_override_row_replaces_the_visibility_and_function_written_before_it() {
    let items = offered(&overriding("    public function ti<|>"));
    let (filter, edit) = override_edit(&items, "title");
    assert_eq!(filter.as_deref(), Some("public function title"));
    assert_eq!(
        edit.range.start,
        Position {
            line: 16,
            character: 4
        }
    );
    assert_eq!(
        edit.range.end,
        Position {
            line: 16,
            character: 22
        }
    );
    assert!(
        edit.new_text.starts_with("public function title("),
        "{}",
        edit.new_text
    );
}

/// No override is offered after a modifier an override would drop, on a line
/// that goes on after the name, or for a method the class already declares.
#[test]
fn an_override_is_not_offered_where_its_text_would_change_the_member() {
    for member in [
        "    static ti<|>",
        "    private ti<|>",
        "    ti<|>(): string { return ''; }",
    ] {
        let items = offered(&overriding(member));
        assert!(items.iter().all(|item| item.label != "title"), "{member}");
    }
    let declared = "    public function title(string $lang = 'en'): string\n    {\n        return 'report';\n    }\n\n    <|>";
    let items = offered(&overriding(declared));
    assert!(items.iter().all(|item| item.label != "title"));
    assert!(items.iter().any(|item| item.label == "build"));
}

/// An error elsewhere in the document is the document's own, and the rows are
/// still offered.
#[test]
fn an_override_is_offered_beside_an_error_elsewhere_in_the_document() {
    let source = overriding("    ti<|>").replace("echo new Report()->title();", "echo $missing;");
    let items = offered(&source);
    assert!(items.iter().any(|item| item.label == "title"));
}
