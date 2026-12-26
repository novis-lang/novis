//! One workspace symbol index, built in one place and invalidated by what
//! changed.
//!
//! `rule:ide/five-features-are-one-reference-index` asks for four things a
//! test can hold: exactly one construction site, the eight readers it names and
//! no ninth, an invalidation that stops at the file that changed and the files
//! that read it, and a scope that selects which files are indexed rather than
//! which code does the indexing. The bound the index has to stay under with
//! all of that warm is `tests/latency.rs`'s, beside the cold one it already
//! measured.
//!
//! The fixtures are on disk rather than buffers alone, on
//! `tests/publish.rs`'s terms: a `require` resolves against the requiring
//! file's own directory, and a workspace pass walks a directory for `.nvs`
//! files, so both halves need files to find.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use nvs_lsp::reach::{Reach, reach};
use nvs_lsp::{CheckScope, DeclKind, Documents, SymbolIndex, Unused, Visibility, path_of, uri_of};
use nvs_test::temp::TempDir;

/// A new scratch directory for the case `name`.
fn temp(name: &str) -> TempDir {
    TempDir::new(nvs_repo::scratch(&format!("lsp-index-{name}")))
}

/// Opens `name` as a buffer over the file already written there.
fn open(dir: &TempDir, documents: &mut Documents, name: &str, text: &str) {
    let uri = uri_of(&dir.at(name)).expect("a temp path is UTF-8");
    documents.open(uri, 1, text.to_owned());
}

/// A class with a property and a method, so the index has a member declaration
/// to hold and a member use to resolve.
const LIB: &str = "<?nvs\nclass Counter {\n    public int $count = 0;\n    \
                   public function bump(): int {\n        return $this->count;\n    }\n}\n";

/// The document that requires [`LIB`] and uses both of its names.
const MAIN: &str = "<?nvs\nrequire 'lib.nvs';\nvar $c = new Counter();\necho $c->bump();\n";

/// A document in the same directory that requires nothing and is required by
/// nothing — the "and nothing else" half of two of the cases below.
const LONE: &str = "<?nvs\nclass Lonely {\n    public function greet(): string {\n        \
                    return \"hi\";\n    }\n}\n";

/// One class writing every modifier shape the visibility field has to tell
/// apart, including the two that are written as nothing and the one that
/// restricts writes rather than reads.
const MODIFIED: &str = "<?nvs\nclass Modified {\n    public int $open = 0;\n    \
                        private int $shut = 0;\n    protected int $kin = 0;\n    \
                        int $bare = 0;\n    public private(set) int $written = 0;\n    \
                        private const HIDDEN = 1;\n    \
                        private function tell(): int {\n        return $this->shut;\n    }\n}\n";

/// The file name at the end of a path, for an assertion a reader can read.
fn name_of(path: &Path) -> String {
    path.file_name()
        .expect("an indexed path names a file")
        .to_string_lossy()
        .into_owned()
}

/// The names of a set of paths, sorted.
fn names(paths: &[PathBuf]) -> Vec<String> {
    let mut found: Vec<String> = paths.iter().map(|path| name_of(path)).collect();
    found.sort();
    found
}

/// Every `.rs` file under `dir`, recursively.
fn rust_sources(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display()));
    for entry in entries {
        let path = entry.expect("a readable directory entry").path();
        if path.is_dir() {
            rust_sources(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// This crate's own source files.
fn crate_sources() -> Vec<PathBuf> {
    let mut found = Vec::new();
    rust_sources(&nvs_repo::path("crates/nvs-lsp/src"), &mut found);
    assert!(found.len() > 5, "the crate's source was not found");
    found
}

/// Which files hold `needle` in code — a line that is a comment does not count,
/// because a module doc saying what the one construction site is would
/// otherwise read as a second one.
fn code_hits(needle: &str) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    for path in crate_sources() {
        let text =
            fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        // A function that returns the type ends its signature with the same
        // text, and so does an `impl` block of the type. Neither builds anything.
        let returns = format!("-> {needle}");
        let implements = format!("impl {needle}");
        let hits = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .filter(|line| {
                line.contains(needle) && !line.contains(&returns) && !line.contains(&implements)
            })
            .count();
        if hits > 0 {
            found.push((name_of(&path), hits));
        }
    }
    // A directory lists its entries in the filesystem's order, which is sorted on NTFS and not on
    // ext4, so the result is sorted by file name.
    found.sort();
    found
}

/// The index is built in exactly one place, and every other module that ever
/// names it reads one.
///
/// `rule:ide/five-features-are-one-reference-index`'s structural check, and the
/// thing it is guarding against is not a second `SymbolIndex` type — it is a
/// feature that walks the front end for names of its own because reaching the
/// index from where it sits was inconvenient. So what is counted is the entry
/// construction: one place builds an indexed file, and it is `index.rs`.
#[test]
fn the_crate_has_exactly_one_symbol_index_construction_site() {
    let built = code_hits("Indexed {");
    // The declaration and the one literal, both in `index.rs`, and the
    // decoder of the on-disk index, which restores what that literal built
    // and walks no front end. Nothing anywhere else.
    assert_eq!(
        built,
        vec![("disk_index.rs".to_owned(), 1), ("index.rs".to_owned(), 2)],
        "an indexed file is built somewhere other than index.rs, or more than \
         once inside it: {built:?}"
    );

    // `build` is called only by the module that owns the store it reads, which
    // is what makes every reader's `&SymbolIndex` come from the same place: a
    // caller anywhere else would be a second index with staleness of its own.
    // `server.rs` builds three and all are that module's: the session's,
    // refreshed as documents arrive; the one a `.lspt` case is answered
    // against; and the `Workspace` `nvs code` asks by name. The last two are
    // built for one question and dropped with its answer.
    // `SymbolIndex::planned` is the session's index before it is settled, and
    // is held to the same rule. `index.rs` defines `build`, and its own tests
    // build one over a scratch tree to reach the postings, which only that
    // module can read.
    for (file, _) in code_hits("SymbolIndex::build")
        .into_iter()
        .chain(code_hits("SymbolIndex::planned"))
    {
        assert!(
            file == "server.rs" || file == "index.rs",
            "the index is built outside the one module that owns one: {file}"
        );
    }

    // Every other module reads a `&SymbolIndex`, with a lifetime where the
    // reference is a struct's field. A module holding one by value
    // is a module that built it, and an import is how one says the name at all
    // before it can take a reference to it. `lib.rs` is the crate's export list
    // rather than a reader, and naming the type there is what makes it public
    // at all; `server.rs` is the owner above.
    for path in crate_sources() {
        let file = name_of(&path);
        if matches!(file.as_str(), "index.rs" | "lib.rs" | "server.rs") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("a crate source");
        let held: Vec<&str> = text
            .lines()
            .map(str::trim_start)
            .filter(|line| !line.starts_with("//") && !line.starts_with("use "))
            .filter(|line| {
                line.contains("SymbolIndex")
                    && !line.contains("&SymbolIndex")
                    && !line.contains("&crate::SymbolIndex")
                    && !line.contains("&'a SymbolIndex")
            })
            .collect();
        assert!(
            held.is_empty(),
            "{file} names SymbolIndex other than behind a `&`; a reader takes \
             one by reference and the one construction site is index.rs: {held:?}"
        );
    }
}

/// The index's read-only methods that answer nobody's feature: how much it
/// holds, whether it holds one file, how many of its files had errors, which
/// entry points read one file, which doc comment tags name a file, which entry
/// points wait to be settled, how much work its analyses did, whether it
/// changed since it was written to disk, and the write itself.
///
/// The refresh path, the server's loop, `nvs code`, a file move's `require`
/// and doc comment file target rewrite and this suite ask these; a feature asks the queries beside them,
/// which is what [`every_reader_queries_the_one_index`] counts. `work` is
/// asked by `tests/incremental.rs` alone, `generation` and `save_to` by the
/// server's idle write and that suite, and `workers_running` by that suite's
/// test that a settled index runs no worker. `all_declarations` is the walk of
/// the stored entries that a type's rename reads for a clash, and `types` is
/// the type table completion lists every type from. `read_digest` is asked by `nvs code`
/// before it writes, to refuse a file that changed after its analysis read
/// it, and `erring_files` by its warning, to name the files with errors.
/// `input_paths` is asked by the server's file watcher, to watch the
/// configuration files outside the `.nvs` files, `doc_paths` by the watcher
/// and the client's registration, to watch each file a doc tag names, and
/// `names_input` by a watched-file event, to learn whether it names a
/// configuration file. None of them looks a name up.
const BOOKKEEPING: [&str; 19] = [
    "files",
    "read_digest",
    "erring_files",
    "all_declarations",
    "types",
    "holds",
    "len",
    "is_empty",
    "files_with_errors",
    "readers",
    "linked",
    "pending",
    "work",
    "generation",
    "save_to",
    "workers_running",
    "input_paths",
    "doc_paths",
    "names_input",
];

/// Eight readers, and each one of them is a query against the one index.
///
/// The count is half of `rule:ide/five-features-are-one-reference-index`,
/// which names the five reference features, the file-kind reader, the
/// workspace symbol search and the call graph
/// (`rule:ide/used-by-counts-the-routes-and-tests-that-reach-a-method`) — so a
/// ninth is a decision and not a slice. The other half is that each of the
/// eight *reads* the index: a feature
/// that walks the front end for names of its own is what the rule refuses, and
/// the construction-site test above cannot see one, because such a feature
/// builds no index at all.
///
/// The two sets have to match in both directions. A query nothing outside
/// `index.rs` calls is a reader that was quietly dropped; a read-only method
/// the table below does not name is a ninth reader that arrived without the
/// decision. A ninth feature answered from a query one of these eight already
/// makes is the one case this cannot see, and `tests/handshake.rs`'s closed
/// capability set is what catches that one.
#[test]
fn every_reader_queries_the_one_index() {
    // Each reader, and what it answers from. Six of them answer a request, the
    // dimming is published unasked, and the call graph is what the "used by"
    // lens walks and call hierarchy reads one step at a time.
    let readers: [(&str, &[&str]); 8] = [
        (
            "textDocument/references",
            &["occurrences", "declaration", "imports_of", "mentions_of"],
        ),
        (
            "textDocument/documentHighlight",
            &["occurrences_in", "mentions_in"],
        ),
        (
            "textDocument/codeLens",
            &[
                "declarations_in",
                "occurrences",
                "subtypes",
                "overridden",
                "overriders",
                "queries_in",
                "parses",
                "programs_reaching",
            ],
        ),
        (
            "textDocument/prepareTypeHierarchy",
            &["supertypes", "subtypes"],
        ),
        ("unused-member dimming", &["dimmed", "project", "unused"]),
        ("nvs/fileKinds", &["sole_kinds", "declarations_in"]),
        ("workspace/symbol", &["matching"]),
        (
            "the call graph",
            &[
                "declaration",
                "occurrences",
                "requests",
                "unfollowed",
                "called_by_name",
                "taken_as_value",
                "calls_a_value",
                "value_call_arity",
                "constructs",
                "named_at_run_time",
                "reflected",
                "reflection_names",
                "overridden",
                "occurrences_in",
                "requests_in",
            ],
        ),
    ];

    let mut queried: BTreeSet<&str> = BTreeSet::new();
    for (reader, queries) in readers {
        for query in queries {
            let callers: Vec<(String, usize)> = code_hits(&format!(".{query}("))
                .into_iter()
                .filter(|(file, _)| file != "index.rs")
                .collect();
            assert!(
                !callers.is_empty(),
                "{reader} is one of the seven readers and nothing outside \
                 index.rs calls `{query}`"
            );
            queried.insert(query);
        }
    }

    // Every read-only method the index offers. `build`, `planned`, `refresh`
    // and `settle` are not among them: they make or take the index mutably, and holding
    // one that way is the construction site's business rather than a feature's.
    let source = fs::read_to_string(nvs_repo::path("crates/nvs-lsp/src/index.rs"))
        .expect("the index's own source");
    let offered: BTreeSet<&str> = source
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("pub fn "))
        .filter_map(|rest| rest.split_once("(&self"))
        .map(|(name, _)| name)
        .filter(|name| !BOOKKEEPING.contains(name))
        .collect();

    assert_eq!(
        offered, queried,
        "the index's read side and the eight readers' queries are not the same \
         set, so a reader was dropped or a ninth one was added"
    );
}

/// The declaration side and the occurrence side, from one walk.
#[test]
fn the_index_holds_every_declaration_and_every_resolved_use() {
    let dir = temp("holds");
    dir.write("lib.nvs", LIB);
    dir.write("main.nvs", MAIN);

    let mut documents = Documents::new();
    open(&dir, &mut documents, "main.nvs", MAIN);
    let index = SymbolIndex::build(&documents, CheckScope::Open, None);

    // The required file is indexed although nobody opened it: an open
    // document's graph is in scope under either value of
    // `rule:ide/check-scope-defaults-to-the-workspace`.
    assert!(
        index.holds(&dir.at("lib.nvs")),
        "the required file is indexed"
    );

    let class = index
        .declaration("Counter")
        .expect("the class the graph declares");
    assert_eq!(class.kind, DeclKind::Class);
    assert_eq!(name_of(&class.site.path), "lib.nvs");

    assert_eq!(
        index.declaration("Counter::bump").map(|found| found.kind),
        Some(DeclKind::Method),
        "a method is a declared name, spelled Class::member"
    );
    assert_eq!(
        index.declaration("Counter::$count").map(|found| found.kind),
        Some(DeclKind::Property),
        "a property keeps its sigil, which is what tells C::$x from C::x"
    );

    // The occurrence side: the use is in the file that wrote it, not in the
    // file that declared it.
    let used = index.occurrences("Counter");
    assert_eq!(
        used.iter()
            .map(|found| name_of(&found.site.path))
            .collect::<Vec<_>>(),
        vec!["main.nvs"],
        "`new Counter()` is an occurrence of the class, in main.nvs"
    );
    let called = index.occurrences("Counter::bump");
    assert_eq!(
        called.len(),
        1,
        "the call resolved to the method, once: {called:?}"
    );
    assert_eq!(name_of(&called[0].site.path), "main.nvs");
}

/// A declaration records the visibility it was written with, and `public` when
/// nothing was written.
///
/// Unused-member dimming is the whole reason this is here
/// (`rule:ide/five-features-are-one-reference-index`): "no occurrence anywhere
/// in the index" means unreachable for a private member and means nothing at
/// all for a public one, so a field that defaulted the wrong way would dim a
/// library's entire public surface.
#[test]
fn a_declaration_records_the_visibility_it_was_written_with() {
    let dir = temp("visibility");
    dir.write("lib.nvs", MODIFIED);

    let mut documents = Documents::new();
    open(&dir, &mut documents, "lib.nvs", MODIFIED);
    let index = SymbolIndex::build(&documents, CheckScope::Open, None);

    let seen = |symbol: &str| {
        index
            .declaration(symbol)
            .unwrap_or_else(|| panic!("{symbol} is declared"))
            .visibility
    };

    assert_eq!(seen("Modified::$open"), Visibility::Public);
    assert_eq!(seen("Modified::$shut"), Visibility::Private);
    assert_eq!(seen("Modified::$kin"), Visibility::Protected);
    assert_eq!(seen("Modified::HIDDEN"), Visibility::Private);
    assert_eq!(seen("Modified::tell"), Visibility::Private);

    // Two defaults, and they are the same default: a member written with no
    // modifier at all is public, and so is the class itself, which carries no
    // modifier list to read.
    assert_eq!(seen("Modified::$bare"), Visibility::Public);
    assert_eq!(seen("Modified"), Visibility::Public);

    // `private(set)` restricts writes and leaves the member readable, so it is
    // not a private member and dimming it would hide a name in use.
    assert_eq!(seen("Modified::$written"), Visibility::Public);
}

/// A change drops the file and the files whose analysis read it, and leaves
/// everything else exactly where it was.
#[test]
fn a_change_invalidates_the_file_and_its_readers_and_nothing_else() {
    let dir = temp("invalidate");
    dir.write("lib.nvs", LIB);
    dir.write("main.nvs", MAIN);
    dir.write("lone.nvs", LONE);

    let mut documents = Documents::new();
    open(&dir, &mut documents, "lib.nvs", LIB);
    open(&dir, &mut documents, "main.nvs", MAIN);
    open(&dir, &mut documents, "lone.nvs", LONE);

    let mut index = SymbolIndex::build(&documents, CheckScope::Open, None);
    assert_eq!(index.len(), 3, "three files, three entries");
    let untouched: Vec<_> = index.declarations_in(&dir.at("lone.nvs")).to_vec();
    assert!(!untouched.is_empty(), "the third file declares something");

    // The edited file is required by main.nvs and by nothing else.
    let refreshed = index.refresh(&documents, &dir.at("lib.nvs"));
    let dropped = refreshed.dropped;
    assert_eq!(
        names(&dropped),
        vec!["lib.nvs".to_owned(), "main.nvs".to_owned()],
        "the file that changed and the file that read it, and nothing else"
    );
    assert_eq!(
        index.declarations_in(&dir.at("lone.nvs")),
        untouched.as_slice(),
        "a file that neither changed nor read what did was re-indexed anyway"
    );
    assert_eq!(index.len(), 3, "everything dropped was built again");
    // Both entries it re-analysed are open, so both analyses come back, each
    // at the version its document is at: the server publishes from them.
    let analysed: Vec<(PathBuf, i32)> = refreshed
        .analysed
        .iter()
        .map(|(uri, analysed)| (path_of(uri).expect("a file URI"), analysed.version))
        .collect();
    let opened: Vec<(PathBuf, i32)> = analysed
        .iter()
        .map(|(path, _)| {
            let uri = uri_of(path).expect("a UTF-8 path");
            (path.clone(), documents.get(&uri).expect("open").version())
        })
        .collect();
    assert_eq!(
        names(
            &analysed
                .iter()
                .map(|(path, _)| path.clone())
                .collect::<Vec<_>>()
        ),
        vec!["lib.nvs".to_owned(), "main.nvs".to_owned()],
        "the refresh did not hand back the analyses of the open entries it re-analysed"
    );
    assert_eq!(
        analysed, opened,
        "an analysis was handed back at a stale version"
    );

    // The other direction is not symmetric, and that is the point: lib.nvs
    // does not read main.nvs, so editing main.nvs leaves it alone.
    let dropped = index.refresh(&documents, &dir.at("main.nvs")).dropped;
    assert_eq!(
        names(&dropped),
        vec!["main.nvs".to_owned()],
        "editing a document invalidated a file that only it requires"
    );
}

/// A reader nobody has open waits for `settle`, and keeps its files indexed
/// while it waits. The open document is re-indexed at once.
#[test]
fn a_reader_that_is_not_open_waits_and_keeps_its_files() {
    let dir = temp("pending");
    dir.write("lib.nvs", LIB);
    dir.write("main.nvs", MAIN);
    let mut documents = Documents::new();
    open(&dir, &mut documents, "lib.nvs", LIB);

    let mut index = SymbolIndex::build(&documents, CheckScope::Workspace, Some(dir.root()));
    assert!(index.pending().is_empty(), "`build` settles every entry");
    let calls = |index: &SymbolIndex| {
        index
            .occurrences_in(&dir.at("main.nvs"))
            .iter()
            .filter(|used| &*used.symbol == "Counter::bump")
            .count()
    };
    assert_eq!(calls(&index), 1, "main.nvs calls `bump` once");

    // The method is renamed in the open buffer, so the call in main.nvs no
    // longer resolves to it.
    let renamed = LIB.replace("bump", "step");
    let uri = uri_of(&dir.at("lib.nvs")).expect("a temp path is UTF-8");
    assert!(documents.change(&uri, 2, renamed));
    let refreshed = index.refresh(&documents, &dir.at("lib.nvs"));
    assert_eq!(
        names(&refreshed.dropped),
        vec!["lib.nvs".to_owned()],
        "only the open document is re-indexed before the next answer"
    );
    assert_eq!(
        names(&index.pending().iter().cloned().collect::<Vec<_>>()),
        vec!["main.nvs".to_owned()],
        "the reader nobody has open waits"
    );
    assert!(
        index.declaration("Counter::step").is_some(),
        "the open document's new declaration is indexed at once"
    );
    assert_eq!(
        calls(&index),
        1,
        "a waiting reader keeps the uses its last analysis found"
    );

    index.settle(&documents);
    assert!(index.pending().is_empty(), "`settle` empties the queue");
    assert_eq!(
        calls(&index),
        0,
        "the settled reader is indexed against the renamed method"
    );
}

/// `nvs.check.scope` widens which files are indexed and changes nothing about
/// how one is.
#[test]
fn check_scope_selects_the_tree_and_never_the_construction_site() {
    let dir = temp("scope");
    dir.write("lib.nvs", LIB);
    dir.write("main.nvs", MAIN);
    dir.write("lone.nvs", LONE);

    let mut documents = Documents::new();
    open(&dir, &mut documents, "main.nvs", MAIN);

    // The same root either way, so the only difference is the setting.
    let open = SymbolIndex::build(&documents, CheckScope::Open, Some(dir.root()));
    let workspace = SymbolIndex::build(&documents, CheckScope::Workspace, Some(dir.root()));

    assert!(
        !open.holds(&dir.at("lone.nvs")),
        "the default scope is the open documents and their graphs, and nobody \
         opened or required lone.nvs"
    );
    assert!(
        workspace.holds(&dir.at("lone.nvs")),
        "a workspace pass indexes a file nobody opened"
    );
    assert_eq!(
        workspace.declaration("Lonely").map(|found| found.kind),
        Some(DeclKind::Class),
        "the widened tree is what the wider answer comes from"
    );

    // The file both scopes reached is indexed identically, which is what says
    // the scope selected the tree rather than a second way of building one.
    assert_eq!(
        open.declarations_in(&dir.at("main.nvs")),
        workspace.declarations_in(&dir.at("main.nvs")),
    );
    assert_eq!(
        open.occurrences_in(&dir.at("lib.nvs")),
        workspace.occurrences_in(&dir.at("lib.nvs")),
    );
}

/// The classes of a file that nothing names, before and after the program
/// writes a class query: the query may list any class, so it keeps every
/// class in use, one with no type above it too (`rule:programs/classes`).
// covers: tools:editor/nvs-lsp
#[test]
fn a_class_query_keeps_every_class_it_can_list_in_use() {
    const PLAIN: &str = "<?nvs\nclass Plain {\n    public function hello(): string {\n        \
                         return \"h\";\n    }\n}\n";
    let unused_classes = |main: &str| -> Vec<String> {
        let dir = temp("class-query");
        dir.write("plain.nvs", PLAIN);
        dir.write("main.nvs", main);
        let mut documents = Documents::new();
        open(&dir, &mut documents, "main.nvs", main);
        let index = SymbolIndex::build(&documents, CheckScope::Open, None);
        index
            .unused(&dir.at("plain.nvs"), &Unused::default())
            .into_iter()
            .filter(|declared| declared.kind == DeclKind::Class)
            .map(|declared| declared.symbol.to_string())
            .collect()
    };

    assert_eq!(
        unused_classes("<?nvs\nrequire 'plain.nvs';\necho 1;\n"),
        vec!["Plain".to_owned()],
        "nothing names `Plain` and nothing lists it"
    );
    assert_eq!(
        unused_classes(
            "<?nvs\nrequire 'plain.nvs';\n\
             foreach (Core\\Program::classes() as var $found) {\n    echo $found->name;\n}\n"
        ),
        Vec::<String>::new(),
        "a class query may list `Plain`, so it is in use"
    );
}

/// Two routes and three tests over a chain of static calls: a direct caller,
/// a chain of two, a method that calls itself, a test that reaches a handler
/// through `Core\Test::request`, and a method only a callable value reaches.
const SHOP: &str = r#"<?nvs
use Core\Access;
use Core\Audience;
use Core\Http\Method;
use Core\Route;
use Core\Test;

final class Shop
{
    #[Route(path: '/items/{id}', method: Method::Get)]
    #[Access(allow: Audience::Public)]
    public static function show(tainted string $id): void
    {
        echo Shop::price($id);
    }

    #[Route(path: '/total', method: Method::Get)]
    #[Access(allow: Audience::Public)]
    public static function total(): void
    {
        echo Shop::sum(3);
    }

    public static function price(string $id): int
    {
        return Shop::tax(1);
    }

    public static function tax(int $amount): int
    {
        return $amount;
    }

    public static function sum(int $n): int
    {
        if ($n == 0) {
            return 0;
        }
        return Shop::sum($n - 1) + Shop::tax($n);
    }

    public static function untouched(): int
    {
        return 1;
    }
}

final class ShopTest
{
    #[Test]
    public function showsAnItem(): void
    {
        var $response = Test::request(Method::Get, '/items/7');
        Test::assertEquals($response->status(), 200);
    }

    #[Test]
    public function addsTax(): void
    {
        Test::assertEquals(Shop::tax(2), 2);
    }

    #[Test]
    public function takesACallable(): void
    {
        var $later = Shop::untouched;
        Test::assertEquals($later(), 1);
    }
}
"#;

/// The index over [`SHOP`], opened as the one document.
fn shop_index(dir: &TempDir) -> SymbolIndex {
    dir.write("shop.nvs", SHOP);
    let mut documents = Documents::new();
    open(dir, &mut documents, "shop.nvs", SHOP);
    SymbolIndex::build(&documents, CheckScope::Open, None)
}

/// The strings a test compares a [`Reach`] with.
fn reached(routes: &[&str], tests: &[&str], at_least: bool) -> Reach {
    Reach {
        routes: routes.iter().map(|route| (*route).to_owned()).collect(),
        tests: tests.iter().map(|test| (*test).to_owned()).collect(),
        at_least,
    }
}

/// Each use records the method it is written in, and a use outside every
/// method records none.
#[test]
fn an_occurrence_records_the_method_it_is_written_in() {
    let dir = temp("caller");
    let index = shop_index(&dir);

    let callers: BTreeSet<Option<String>> = index
        .occurrences("Shop::tax")
        .into_iter()
        .map(|used| used.caller.as_deref().map(str::to_owned))
        .collect();
    let want: BTreeSet<Option<String>> = ["Shop::price", "Shop::sum", "ShopTest::addsTax"]
        .into_iter()
        .map(|caller| Some(caller.to_owned()))
        .collect();
    assert_eq!(callers, want, "each call to tax names the method around it");

    let route = index
        .declaration("Shop::show")
        .expect("the handler is declared");
    assert_eq!(route.routes, vec!["GET /items/{id}".to_owned()]);
    assert!(!route.test, "a handler is no test");
    assert!(
        index
            .declaration("ShopTest::addsTax")
            .is_some_and(|declared| declared.test),
        "a #[Test] method is marked"
    );

    let sent = index.requests("Shop::show");
    assert_eq!(
        sent.iter()
            .map(|request| request.caller.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("ShopTest::showsAnItem")],
        "the literal path matched the route, and the request is an edge to its handler"
    );
}

/// A route handler and a test that call the method themselves reach it.
#[test]
fn a_direct_caller_reaches_the_method() {
    let dir = temp("direct");
    let index = shop_index(&dir);
    assert_eq!(
        reach(&index, "Shop::price"),
        reached(&["GET /items/{id}"], &["ShopTest::showsAnItem"], false),
        "show calls price, and the test requests show's path"
    );
}

/// A route reaches the method through a chain of calls, and a test reaches it
/// directly. The count is static, read off the call graph alone.
#[test]
fn a_chain_of_calls_reaches_the_method() {
    let dir = temp("transitive");
    let index = shop_index(&dir);
    assert_eq!(
        reach(&index, "Shop::tax"),
        reached(
            &["GET /items/{id}", "GET /total"],
            &["ShopTest::addsTax", "ShopTest::showsAnItem"],
            false
        ),
    );
}

/// A method that calls itself is visited once, so the walk ends.
#[test]
fn a_recursive_chain_ends() {
    let dir = temp("recursive");
    let index = shop_index(&dir);
    assert_eq!(
        reach(&index, "Shop::sum"),
        reached(&["GET /total"], &[], false)
    );
}

/// A method taken as a callable value is reached by the method that takes
/// it, which may run it or hand it on.
#[test]
fn a_method_taken_as_a_callable_is_reached_by_its_taker() {
    let dir = temp("taker");
    let index = shop_index(&dir);
    assert_eq!(
        reach(&index, "Shop::untouched"),
        reached(&[], &["ShopTest::takesACallable"], false)
    );
}

/// Methods taken as callable values, and the methods that run a callable
/// value: with any number of arguments, through a signature of one and of
/// three parameters, and by passing it on to `Core\Arr::map`.
const CALLABLES: &str = r#"<?nvs
use Core\Arr;
use Core\Test;

final class Jobs
{
    public static function none(): int
    {
        return 1;
    }

    public static function mapped(int $n): int
    {
        return $n * 2;
    }
}

final class Runner
{
    public static function anyCount(callable $f): mixed
    {
        return $f();
    }

    public static function withOne(callable(int): int $f): int
    {
        return $f(1);
    }

    public static function withThree(callable(int, int, int): int $f): int
    {
        return $f(1, 2, 3);
    }

    public static function mapAll(callable(int): int $f): mixed
    {
        return Arr::map([1, 2], $f);
    }
}

final class CallablesTest
{
    #[Test]
    public function takesNone(): void
    {
        Test::assertEquals(Runner::anyCount(Jobs::none), 1);
    }

    #[Test]
    public function mapsOne(): void
    {
        Test::assertEquals(Runner::withOne(Jobs::mapped), 2);
    }

    #[Test]
    public function takesAgain(): void
    {
        Test::assertEquals(Runner::anyCount(Jobs::none), 1);
    }

    #[Test]
    public function threes(): void
    {
        Test::assertEquals(Runner::withThree(fn(int $a, int $b, int $c): int => $a + $b + $c), 6);
    }

    #[Test]
    public function mapsAll(): void
    {
        Test::assertEquals(Runner::mapAll(fn(int $n): int => $n), [1, 2]);
    }

    #[Test]
    public function mapsDirectly(): void
    {
        Test::assertEquals(Arr::map([1, 2], Jobs::mapped), [2, 4]);
    }
}
"#;

/// The index over [`CALLABLES`], opened as the one document.
fn callables_index(dir: &TempDir) -> SymbolIndex {
    dir.write("callables.nvs", CALLABLES);
    let mut documents = Documents::new();
    open(dir, &mut documents, "callables.nvs", CALLABLES);
    SymbolIndex::build(&documents, CheckScope::Open, None)
}

/// A method taken as a value is reached by every method that calls a
/// callable value it fits: one of any parameter count, and one through a
/// signature with no more parameters than the method takes.
#[test]
fn a_callable_value_is_reached_by_every_function_that_calls_one_it_fits() {
    let dir = temp("value-calls");
    let index = callables_index(&dir);
    assert_eq!(
        reach(&index, "Jobs::mapped"),
        reached(
            &[],
            &[
                "CallablesTest::mapsAll",
                "CallablesTest::mapsDirectly",
                "CallablesTest::mapsOne",
                "CallablesTest::takesAgain",
                "CallablesTest::takesNone",
            ],
            false
        ),
        "withThree calls with three arguments, and mapped takes one"
    );
    assert_eq!(
        reach(&index, "Jobs::none"),
        reached(
            &[],
            &[
                "CallablesTest::mapsAll",
                "CallablesTest::takesAgain",
                "CallablesTest::takesNone",
            ],
            false
        ),
        "withOne and withThree pass arguments that none does not take"
    );
}

/// A callable value passed on to a `Core` method's `callable` parameter is a
/// call of it, and a method reference written in the call is not: its taker
/// already reaches it.
#[test]
fn a_callable_passed_to_core_is_reached_by_the_function_that_passes_it() {
    let dir = temp("core-callable");
    let index = callables_index(&dir);
    let callers: BTreeSet<Option<&str>> = index
        .calls_a_value()
        .into_iter()
        .map(|call| call.caller.as_deref())
        .collect();
    assert_eq!(
        callers,
        [
            "Runner::anyCount",
            "Runner::mapAll",
            "Runner::withOne",
            "Runner::withThree",
        ]
        .into_iter()
        .map(Some)
        .collect(),
        "mapsDirectly passes a method reference, which is no call of a value"
    );
    assert!(
        reach(&index, "Jobs::none")
            .tests
            .contains(&"CallablesTest::mapsAll".to_owned()),
        "mapAll passes its callable to Arr::map, which runs it"
    );
}

/// A test that calls a method by a name it holds in a variable, through
/// `Core\Reflect`.
const BY_NAME: &str = r#"<?nvs
use Core\Reflect;
use Core\Reflect\ClassInfo;
use Core\Test;

class Report
{
    public function total(): int
    {
        return 3;
    }
}

class Caller
{
    public static function run(ClassInfo $info, mixed $object, string $name): mixed
    {
        return $info->call($object, $name, []);
    }
}

class ReportTest
{
    #[Test]
    public function callsByName(): void
    {
        var $report = new Report();
        Test::assertEquals(Caller::run(Reflect::forObject($report), $report, 'to' . 'tal'), 3);
    }
}
"#;

/// The index over `text`, written as `name` and opened as the one document.
fn index_of(dir: &TempDir, name: &str, text: &str) -> SymbolIndex {
    dir.write(name, text);
    let mut documents = Documents::new();
    open(dir, &mut documents, name, text);
    SymbolIndex::build(&documents, CheckScope::Open, None)
}

/// A call through `Core\Reflect` whose class and name are both unknown may
/// run any method, so every answer says its count is at least that, and
/// `unused` lists no method.
#[test]
fn a_call_by_name_through_reflect_makes_every_count_at_least() {
    let dir = temp("by-name");
    let index = index_of(&dir, "report.nvs", BY_NAME);
    assert_eq!(reach(&index, "Report::total"), reached(&[], &[], true));
    let methods: Vec<String> = index
        .unused(&dir.at("report.nvs"), &Unused::default())
        .into_iter()
        .filter(|declared| declared.kind == DeclKind::Method)
        .map(|declared| declared.symbol.to_string())
        .collect();
    assert!(methods.is_empty(), "no method is unused: {methods:?}");
}

/// One test per way a `ClassInfo` call can name a method: by a literal name
/// on an object of a class nothing traces, by a computed name on a class a
/// variable's type gives, by a literal name on `X::class`, and a `construct`
/// on a class written as a string.
const REFLECT: &str = r#"<?nvs
use Core\Reflect;
use Core\Test;

class Invoice
{
    public function total(): int
    {
        return 3;
    }

    public function tax(): int
    {
        return 1;
    }
}

class Receipt
{
    public function constructor()
    {
    }

    public function total(): int
    {
        return 5;
    }
}

class Order
{
    public function count(): int
    {
        return 2;
    }
}

class SpecialOrder extends Order
{
    public function label(): string
    {
        return 'special';
    }
}

class Unrelated
{
    public function count(): int
    {
        return 9;
    }

    public function other(): int
    {
        return 1;
    }
}

class ReflectTest
{
    #[Test]
    public function callsTotal(): void
    {
        mixed $value = new Invoice();
        Test::assertEquals(Reflect::forObject($value)->call($value, 'total', []), 3);
    }

    #[Test]
    public function callsOnOrder(): void
    {
        Order $order = new SpecialOrder();
        string $name = 'co' . 'unt';
        var $info = Reflect::forObject($order);
        Test::assertEquals($info->call($order, $name, []), 2);
    }

    #[Test]
    public function callsTax(): void
    {
        var $invoice = new Invoice();
        Test::assertEquals(Reflect::forClass(Invoice::class)?->call($invoice, 'tax', []), 1);
    }

    #[Test]
    public function builds(): void
    {
        Test::assertEquals(Reflect::forClass('Receipt')?->construct([]) === null, false);
    }
}
"#;

/// A `ClassInfo` call with a literal name on an object of an unknown class
/// may run every method of that name.
#[test]
fn a_reflect_call_with_a_literal_name_reaches_each_method_of_that_name() {
    let dir = temp("reflect-literal");
    let index = index_of(&dir, "reflect.nvs", REFLECT);
    for method in ["Invoice::total", "Receipt::total"] {
        assert_eq!(
            reach(&index, method),
            reached(&[], &["ReflectTest::callsTotal"], false),
            "callsTotal calls total by a literal name"
        );
    }
}

/// A `ClassInfo` call on a class the index traces may run every method of
/// that class and of the classes below it, and only the one method where
/// the name is a literal too. A `construct` runs the class's constructor.
#[test]
fn a_reflect_call_on_a_known_class_reaches_each_of_its_methods() {
    let dir = temp("reflect-class");
    let index = index_of(&dir, "reflect.nvs", REFLECT);
    for method in ["Order::count", "SpecialOrder::label"] {
        assert_eq!(
            reach(&index, method),
            reached(&[], &["ReflectTest::callsOnOrder"], false),
            "callsOnOrder calls a method of an Order by a computed name"
        );
    }
    assert_eq!(
        reach(&index, "Unrelated::count"),
        reached(&[], &[], false),
        "no call can name a method of Unrelated"
    );
    assert_eq!(
        reach(&index, "Invoice::tax"),
        reached(&[], &["ReflectTest::callsTax"], false),
        "callsTax calls Invoice::tax by its class and name"
    );
    assert_eq!(
        reach(&index, "Receipt::constructor"),
        reached(&[], &["ReflectTest::builds"], false),
        "builds constructs a Receipt"
    );
}

/// `unused` counts a method a `ClassInfo` call can name as used, and still
/// lists a method no call can name.
#[test]
fn unused_lists_no_method_a_reflect_call_can_name() {
    let dir = temp("reflect-unused");
    let index = index_of(&dir, "reflect.nvs", REFLECT);
    let methods: Vec<String> = index
        .unused(&dir.at("reflect.nvs"), &Unused::default())
        .into_iter()
        .filter(|declared| declared.kind == DeclKind::Method)
        .map(|declared| declared.symbol.to_string())
        .collect();
    assert_eq!(methods, ["Unrelated::count", "Unrelated::other"]);
}

/// One test per way a call may run a method it does not name: through an
/// interface, through a parent's method, on a `mixed` receiver, and through a
/// `class<T>` value, as a static call and as a `new`.
const DISPATCH: &str = r#"<?nvs
use Core\Test;

interface Shape
{
    public function area(): int;
}

final class Square implements Shape
{
    public function area(): int
    {
        return 4;
    }
}

final class Circle implements Shape
{
    public function area(): int
    {
        return 3;
    }
}

class Animal
{
    public function sound(): string
    {
        return '...';
    }
}

class Dog extends Animal
{
    public function sound(): string
    {
        return 'woof';
    }
}

class Puppy extends Dog
{
    public function sound(): string
    {
        return 'yip';
    }
}

class English
{
    public function hello(): string
    {
        return 'hi';
    }
}

class German
{
    public function hello(): string
    {
        return 'hallo';
    }
}

class Task
{
    public function constructor()
    {}

    public static function kind(): string
    {
        return 'task';
    }
}

class EmailTask extends Task
{
    public function constructor()
    {}

    public static function kind(): string
    {
        return 'email';
    }
}

final class Calls
{
    public static function area(Shape $shape): int
    {
        return $shape->area();
    }

    public static function hear(Animal $animal): string
    {
        return $animal->sound();
    }

    public static function bark(Dog $dog): string
    {
        return $dog->sound();
    }

    public static function greet(mixed $value): mixed
    {
        return $value->hello();
    }

    public static function make(class<Task> $cls): Task
    {
        return new $cls();
    }

    public static function kindOf(class<Task> $cls): string
    {
        return $cls::kind();
    }
}

final class DispatchTest
{
    #[Test]
    public function measures(): void
    {
        Test::assertEquals(Calls::area(new Square()), 4);
    }

    #[Test]
    public function hears(): void
    {
        Test::assertEquals(Calls::hear(new Dog()), 'woof');
    }

    #[Test]
    public function barks(): void
    {
        Test::assertEquals(Calls::bark(new Puppy()), 'yip');
    }

    #[Test]
    public function greets(): void
    {
        Test::assertEquals(Calls::greet(new German()), 'hallo');
    }

    #[Test]
    public function makes(): void
    {
        string $name = 'EmailTask';
        Calls::make($name as class<Task>);
        Test::assertEquals(1, 1);
    }

    #[Test]
    public function kinds(): void
    {
        string $name = 'EmailTask';
        Test::assertEquals(Calls::kindOf($name as class<Task>), 'email');
    }
}
"#;

/// The index over [`DISPATCH`], opened as the one document.
fn dispatch_index(dir: &TempDir) -> SymbolIndex {
    dir.write("dispatch.nvs", DISPATCH);
    let mut documents = Documents::new();
    open(dir, &mut documents, "dispatch.nvs", DISPATCH);
    SymbolIndex::build(&documents, CheckScope::Open, None)
}

/// A call resolved to an interface's method may run every class's method that
/// implements it, so each of them is reached by the test that calls it.
#[test]
fn a_call_through_an_interface_reaches_every_implementation() {
    let dir = temp("interface");
    let index = dispatch_index(&dir);
    for method in ["Square::area", "Circle::area"] {
        assert_eq!(
            reach(&index, method),
            reached(&[], &["DispatchTest::measures"], false),
            "{method} runs when Calls::area calls Shape::area"
        );
    }
}

/// A call resolved to a parent's method may run every override below it, at
/// any depth, and a call resolved to an override never runs the parent's.
#[test]
fn a_call_to_an_overridden_method_reaches_every_override() {
    let dir = temp("override");
    let index = dispatch_index(&dir);
    assert_eq!(
        reach(&index, "Puppy::sound"),
        reached(&[], &["DispatchTest::barks", "DispatchTest::hears"], false),
        "Animal::sound and Dog::sound may both run Puppy's"
    );
    assert_eq!(
        reach(&index, "Dog::sound"),
        reached(&[], &["DispatchTest::barks", "DispatchTest::hears"], false),
    );
    assert_eq!(
        reach(&index, "Animal::sound"),
        reached(&[], &["DispatchTest::hears"], false),
        "a call resolved to Dog::sound never runs Animal's"
    );
}

/// A call by name on a `mixed` receiver may run every method of that name.
#[test]
fn a_call_on_a_mixed_receiver_reaches_every_method_of_its_name() {
    let dir = temp("mixed");
    let index = dispatch_index(&dir);
    for method in ["English::hello", "German::hello"] {
        assert_eq!(
            reach(&index, method),
            reached(&[], &["DispatchTest::greets"], false),
            "Calls::greet calls hello on a mixed value"
        );
    }
}

/// `$cls::kind()` and `new $cls()` over a `class<Task>` may run the bound's
/// method or constructor, or any override of it below the bound.
#[test]
fn a_dynamic_class_call_reaches_every_method_below_its_bound() {
    let dir = temp("dynamic");
    let index = dispatch_index(&dir);
    for method in ["Task::kind", "EmailTask::kind"] {
        assert_eq!(
            reach(&index, method),
            reached(&[], &["DispatchTest::kinds"], false),
            "{method} runs when Calls::kindOf calls $cls::kind()"
        );
    }
    for ctor in ["Task::constructor", "EmailTask::constructor"] {
        assert_eq!(
            reach(&index, ctor),
            reached(&[], &["DispatchTest::makes"], false),
            "{ctor} runs when Calls::make writes new $cls()"
        );
    }
}

/// Every entry point a workspace index plans is its file's canonical key, so a
/// file the walk found and the same file reached by `require` are one entry.
/// The root is named in a form that is not canonical, and a directory has
/// upper-case letters, because the walk does not canonicalize each file.
/// A class with a route, in a folder two programs reach.
const SERVED_ITEMS: &str = "<?nvs\nnamespace Shop;\n\nuse Core\\Http\\Method;\n\nclass Items {\n    \
                     #[Core\\Route(path: '/items', method: Method::Get)]\n    \
                     #[Core\\Access(allow: Core\\Audience::Public)]\n    \
                     public function list(): string {\n        return 'items';\n    }\n}\n";

/// The program that serves [`SERVED_ITEMS`]'s route.
const SHOP_ENTRY: &str = "<?nvs\nautoload('../src', { prefix: 'Shop', code: true, routes: true, \
                    links: true });\necho Core\\Router::url('Shop\\Items::list');\n";

/// The program that uses [`SERVED_ITEMS`]'s code, with the line it starts with.
const BLOG_ENTRY: &str = "<?nvs\nautoload('../../Shop/src', { prefix: 'Shop', code: true });\n\
                    echo new Shop\\Items()->list();\n";

/// Writes the two programs of [`SERVED_ITEMS`] under `dir`, and gives the path of
/// the class's file.
fn two_programs(dir: &TempDir) -> PathBuf {
    for folder in ["Shop/src", "Shop/public", "Blog/public"] {
        fs::create_dir_all(dir.at(folder)).expect("a scratch directory");
    }
    dir.write("Shop/src/Items.nvs", SERVED_ITEMS);
    dir.write("Shop/public/index.nvs", SHOP_ENTRY);
    dir.write("Blog/public/index.nvs", BLOG_ENTRY);
    dir.at("Shop/src/Items.nvs")
}

/// Each program that reaches `path`, by its last three path parts, with the
/// features `path` has in it.
fn programs_of(index: &SymbolIndex, path: &Path) -> Vec<(String, String)> {
    index
        .programs_reaching(path)
        .into_iter()
        .map(|(entry, features)| {
            let parts: Vec<String> = entry
                .components()
                .rev()
                .take(3)
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            let shown: Vec<String> = parts.into_iter().rev().collect();
            (shown.join("/"), features.to_string())
        })
        .collect()
}

/// The features of each folder of each program are kept in the file the
/// server writes, so a restart that trusts the file still knows which program
/// serves a route.
#[test]
fn an_entrys_folder_features_survive_a_restart() {
    let dir = temp("features-restart");
    let items = two_programs(&dir);
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(dir.root()));
    let index = SymbolIndex::build(&documents, CheckScope::Workspace, Some(dir.root()));
    let before = programs_of(&index, &items);
    assert_eq!(
        before,
        vec![
            ("Blog/public/index.nvs".to_owned(), "code".to_owned()),
            (
                "Shop/public/index.nvs".to_owned(),
                "code, links, routes".to_owned()
            ),
        ],
        "each program reaches the file with the features its own lines add"
    );

    fs::create_dir_all(dir.at("index")).expect("a scratch directory");
    let file = dir.at("index/root.idx");
    index
        .save_to(&file, dir.root())
        .expect("the index is written");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(dir.root()));
    let loaded = SymbolIndex::load_from(&documents, CheckScope::Workspace, Some(dir.root()), &file);
    // A program that scans a folder is analysed again at a start, so the
    // blog's entry is the one whose features can only have come from the file.
    let blog = nvs_diagnostics::canonical_key(&dir.at("Blog/public/index.nvs"));
    assert!(
        !loaded.pending().contains(&blog),
        "nothing of the blog changed, so the start trusts its entry: {:?}",
        loaded.pending()
    );
    assert_eq!(
        programs_of(&loaded, &items),
        before,
        "the folder features were lost across the restart"
    );
}

/// An edited `autoload` line moves the graph row of its file, so the program
/// that wrote it is analysed again, and the lens on a route in another file
/// reads the new features.
#[test]
fn an_edited_autoload_line_updates_every_lens_that_reads_it() {
    let dir = temp("features-edit");
    let items = two_programs(&dir);
    let blog = dir.at("Blog/public/index.nvs");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(dir.root()));
    let uri = uri_of(&blog).expect("a temp path is UTF-8");
    documents.open(uri.clone(), 1, BLOG_ENTRY.to_owned());
    let mut index = SymbolIndex::build(&documents, CheckScope::Workspace, Some(dir.root()));
    assert!(
        programs_of(&index, &items)
            .contains(&("Blog/public/index.nvs".to_owned(), "code".to_owned())),
        "the blog has only the code of the shop's folder"
    );

    let served = BLOG_ENTRY.replace("code: true }", "code: true, routes: true }");
    assert_ne!(served, BLOG_ENTRY, "the edit adds a feature");
    documents.change(&uri, 2, served);
    index.refresh(&documents, &blog);
    index.settle(&documents);
    assert!(
        programs_of(&index, &items).contains(&(
            "Blog/public/index.nvs".to_owned(),
            "code, routes".to_owned()
        )),
        "the lens still reads the features from before the edit: {:?}",
        programs_of(&index, &items)
    );
}

#[test]
fn a_planned_entry_is_its_files_canonical_key() {
    let dir = temp("canonical");
    fs::create_dir_all(dir.at("Lib").join("Sub")).expect("a scratch directory");
    dir.write("main.nvs", "<?nvs\nclass Main {}\n");
    dir.write("Lib/Sub/Item.nvs", "<?nvs\nclass Item {}\n");
    let root = dir.at("Lib").join(Component::ParentDir);
    let index = SymbolIndex::planned(&Documents::new(), CheckScope::Workspace, Some(&root));
    let planned: Vec<&PathBuf> = index.pending().iter().collect();
    assert_eq!(planned.len(), 2, "both files are planned: {planned:?}");
    for path in planned {
        assert_eq!(
            *path,
            nvs_diagnostics::canonical_key(path),
            "the planned path is canonical"
        );
    }
}

/// The file-system work of a cold index, counted per file of the tree
/// (`rule:ide/the-index-is-incremental-and-persistent`). Every tree is one
/// directory of small class files that share one `nvs.toml`, so the data
/// folder's file is never read.
mod work_per_file {
    use super::*;

    /// How many class files each tree holds.
    const FILES: usize = 40;

    /// A directory of [`FILES`] class files and an `nvs.toml` with `settings` in it.
    fn tree(name: &str, settings: &str) -> TempDir {
        let dir = temp(name);
        dir.write("nvs.toml", settings);
        for n in 0..FILES {
            dir.write(
                &format!("C{n}.nvs"),
                &format!("<?nvs\nclass C{n} {{\n    public function n(): int {{\n        return {n};\n    }}\n}}\n"),
            );
        }
        dir
    }

    fn workspace(documents: &Documents, dir: &TempDir) -> SymbolIndex {
        SymbolIndex::build(documents, CheckScope::Workspace, Some(dir.root()))
    }

    /// Each analysis resolves its own file's path a fixed number of times, and
    /// the shared `nvs.toml` is resolved once for the index. The figure is six
    /// a file: the index resolves the entry once and hands the key on, and a
    /// read resolves its path once for the overlay and the pin. The bound
    /// allows one more. Before that it was fourteen.
    #[test]
    fn an_index_resolves_each_files_path_a_bounded_number_of_times_per_file() {
        let dir = tree("work-resolved", "");
        let index = workspace(&Documents::new(), &dir);
        let files = index.work().files;
        let shared = 2;
        assert!(
            files.resolved <= 7 * FILES as u64 + shared,
            "{} paths resolved for {FILES} files",
            files.resolved
        );
        assert!(
            files.read <= FILES as u64 + shared,
            "{} files read for {FILES} files",
            files.read
        );
    }

    /// The shared `nvs.toml` is parsed once for the whole index, not once per
    /// file, and again only after it is written.
    #[test]
    fn an_index_parses_each_settings_file_once_until_it_changes() {
        let dir = tree("work-settings", "");
        let documents = Documents::new();
        assert_eq!(
            workspace(&documents, &dir).work().files.settings,
            1,
            "one `nvs.toml` for {FILES} files"
        );
        assert_eq!(
            workspace(&documents, &dir).work().files.settings,
            0,
            "a second index reads no settings file that did not change"
        );
        dir.write("nvs.toml", "# The tree has no settings.\n");
        assert_eq!(
            workspace(&documents, &dir).work().files.settings,
            1,
            "a written `nvs.toml` is parsed again, once"
        );
    }

    /// The `ledger` fixture as `shop.nvsx` in `dir`, and the `nvs.toml` text
    /// that pins it (`tests/extensions.rs` reads the same fixture).
    pub(super) fn ledger(dir: &TempDir) -> String {
        let fixture = nvs_repo::path("tests/conformance/ext/fixtures/ledger");
        let manifest = fs::read(fixture.join("manifest.json")).expect("the fixture's manifest");
        let receipt = fs::read_to_string(fixture.join("source/Ledger/Receipt.nvs.src"))
            .expect("the fixture's source file");
        let source = format!(
            "{{\"source\": 1, \"files\": [{{\"path\": \"Ledger/Receipt.nvs\", \"text\": {receipt:?}}}]}}"
        );
        let component = wat::parse_str("(component (import \"missing\" (func)))")
            .expect("the component parses");
        let nvsx = nvs_ext::pack::append_section(component, nvs_ext::section::MANIFEST, &manifest);
        let nvsx = nvs_ext::pack::append_section(nvsx, nvs_ext::section::SOURCE, source.as_bytes());
        fs::write(dir.at("shop.nvsx"), &nvsx).expect("a writable scratch file");
        format!(
            "[[extension]]\npath = 'shop.nvsx'\nsha256 = \"{}\"\n",
            nvs_ext::load::pin(&nvsx)
        )
    }

    /// A kept tree is checked against its files, so the analysis after an
    /// edit to `nvs.toml` types against the set the new text pins.
    #[test]
    fn an_edit_to_nvs_toml_reaches_the_next_analysis() {
        let dir = temp("work-edit");
        dir.write("nvs.toml", "");
        let pinned = ledger(&dir);
        let source = "<?nvs\nShop\\Ledger::echoInt(7);\n";
        dir.write("shop.nvs", source);
        let mut documents = Documents::new();
        open(&dir, &mut documents, "shop.nvs", source);
        let uri = uri_of(&dir.at("shop.nvs")).expect("a temp path is UTF-8");
        let pins = |documents: &Documents| {
            nvs_lsp::analyse(documents, &uri)
                .expect("an open document analyses")
                .extension("Shop\\Ledger")
                .is_some()
        };

        assert!(!pins(&documents), "an empty `nvs.toml` pins no extension");
        dir.write("nvs.toml", &pinned);
        assert!(pins(&documents), "the next analysis reads the pinned set");
        dir.write("nvs.toml", "# No extension is pinned now.\n");
        assert!(!pins(&documents), "and the one after reads it unpinned");
    }
}

/// The files a workspace index flags with an error are the files `nvs check`
/// reports one in, however the index was built
/// (`rule:ide/an-autoloaded-file-borrows-its-programs-map`).
mod flagged {
    use nvs_diagnostics::canonical_key;

    use super::*;

    /// How many plain test files the tests folder holds.
    const TESTS: usize = 6;

    /// A module with an empty `nvs.toml`, two classes under `src/` and one
    /// class whose method returns a string where it declares an int. Its
    /// `tests/` folder holds a bootstrap that autoloads `src/`, `main.nvs`
    /// that requires the bootstrap, and [`TESTS`] plain test files that use
    /// the classes.
    fn module(name: &str) -> TempDir {
        let dir = temp(name);
        dir.write("nvs.toml", "");
        dir.write(
            "src/Cart.nvs",
            "<?nvs\nnamespace Shop;\n\nclass Cart\n{\n    public function total(): int\n    \
             {\n        return 3;\n    }\n}\n",
        );
        dir.write(
            "src/Price.nvs",
            "<?nvs\nnamespace Shop;\n\nclass Price\n{\n    public function of(Cart $cart): int\n    \
             {\n        return $cart->total() * 2;\n    }\n}\n",
        );
        dir.write(
            "src/Broken.nvs",
            "<?nvs\nnamespace Shop;\n\nclass Broken\n{\n    public function total(): int\n    \
             {\n        return 'none';\n    }\n}\n",
        );
        dir.write(
            "tests/bootstrap.nvs",
            "<?nvs\nautoload('../src', {prefix: 'Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        dir.write("tests/main.nvs", "<?nvs\nrequire 'bootstrap.nvs';\n");
        for n in 0..TESTS {
            dir.write(
                &format!("tests/Case{n}Test.nvs"),
                &format!(
                    "<?nvs\nuse Shop\\Cart;\nuse Shop\\Price;\n\nfinal class Case{n}Test\n{{\n    \
                     public function run(): int\n    {{\n        Cart $cart = new Cart();\n        \
                     return (new Price())->of($cart) + {n};\n    }}\n}}\n"
                ),
            );
        }
        dir
    }

    /// The paths the workspace's index flags with an error.
    fn flagged(workspace: &nvs_lsp::Workspace) -> Vec<PathBuf> {
        workspace
            .index()
            .erring_files()
            .into_iter()
            .map(|(path, _)| path.to_path_buf())
            .collect()
    }

    /// A plain test file is analysed through the map its bootstrap lends it,
    /// so its `use` lines resolve and it has no error. Only the file with a
    /// real error is flagged.
    #[test]
    fn a_plain_test_file_beside_its_bootstrap_has_no_errors_in_the_workspace_index() {
        let dir = module("plain-test");
        let workspace = nvs_lsp::workspace_from(dir.root(), None);
        assert_eq!(
            flagged(&workspace),
            [canonical_key(&dir.at("src/Broken.nvs"))],
            "only the file with an error is flagged"
        );
    }

    /// A cold load, a load that writes the index file and a load that reads
    /// it back flag the same files.
    #[test]
    fn two_loads_of_an_unchanged_tree_flag_the_same_files_with_errors() {
        let dir = module("two-loads");
        let file = dir.at("index/root.idx");
        let cold = flagged(&nvs_lsp::workspace_from(dir.root(), None));
        let written = flagged(&nvs_lsp::workspace_from(dir.root(), Some(&file)));
        assert!(file.is_file(), "the first load with a file wrote it");
        let read = flagged(&nvs_lsp::workspace_from(dir.root(), Some(&file)));
        assert_eq!(cold, [canonical_key(&dir.at("src/Broken.nvs"))]);
        assert_eq!(written, cold, "the load that wrote the index file");
        assert_eq!(read, cold, "the load that read the index file back");
    }
}

/// `nvs code`'s load: every indexed file and every configuration input is
/// checked by its content, so a loaded index answers as a cold build does
/// after every kind of edit (`rule:ide/the-index-is-incremental-and-persistent`).
///
/// Each step runs [`nvs_lsp::workspace_from`] as two `nvs code` calls do: it
/// loads the file the step before saved, settles, and saves again. Its index
/// is compared with [`nvs_lsp::workspace`]'s, which reads no file.
mod never_stale {
    use nvs_lsp::Workspace;

    use super::*;

    /// Library class `n` of four. `next` calls the following class's
    /// `value`, and `value` and `twice` have names of one length, so an edit
    /// from one call to the other keeps the file's size.
    fn part(n: usize) -> String {
        let next = (n + 1) % 4;
        format!(
            "<?nvs\nnamespace Framework;\n\nclass Part{n}\n{{\n    \
             public function value(int $n): int\n    {{\n        return $n + {n};\n    }}\n\n    \
             public function twice(int $n): int\n    {{\n        return $n * 2;\n    }}\n\n    \
             public function next(int $n): int\n    {{\n        Part{next} $other = new Part{next}();\n        \
             return $other->value($n);\n    }}\n}}\n"
        )
    }

    /// A tree with an empty `nvs.toml`, a library of four classes under
    /// `lib/Framework/`, and two programs, `Blog` and `Shop`, that each
    /// autoload it and their own `src/Home.nvs`. `start.nvs` beside
    /// `nvs.toml` and `tools/script.nvs` are programs of one file.
    fn tree(name: &str) -> TempDir {
        let dir = temp(name);
        dir.write("nvs.toml", "");
        for n in 0..4 {
            dir.write(&format!("lib/Framework/Part{n}.nvs"), &part(n));
        }
        for (at, name) in ["Blog", "Shop"].into_iter().enumerate() {
            dir.write(
                &format!("{name}/main.nvs"),
                &format!(
                    "<?nvs\nautoload('../lib/Framework', {{prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true}});\n\
                     autoload('./src', {{prefix: '{name}', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true}});\n\nuse {name}\\Home;\n\n\
                     Home $home = new Home();\necho $home->total(3), \"\\n\";\n"
                ),
            );
            dir.write(
                &format!("{name}/src/Home.nvs"),
                &format!(
                    "<?nvs\nnamespace {name};\n\nuse Framework\\Part{at};\n\n\
                     class Home\n{{\n    public function total(int $n): int\n    {{\n        \
                     Part{at} $part = new Part{at}();\n        return $part->next($n);\n    }}\n}}\n"
                ),
            );
        }
        dir.write("start.nvs", "<?nvs\necho 1, \"\\n\";\n");
        dir.write(
            "tools/script.nvs",
            "<?nvs\nclass Script\n{\n    public function run(): int\n    {\n        return 1;\n    }\n}\n",
        );
        dir
    }

    /// The index file of `dir`. It is not a `.nvs` file, so the tree does not
    /// hold it.
    fn index_file(dir: &TempDir) -> PathBuf {
        dir.at("index/root.idx")
    }

    /// `nvs code`'s workspace over `dir`: loaded from its index file, settled
    /// and saved.
    fn loaded(dir: &TempDir) -> Workspace {
        nvs_lsp::workspace_from(dir.root(), Some(&index_file(dir)))
    }

    /// Every field the index holds for each file, in path order, and which
    /// entry points read it.
    fn rendered(index: &SymbolIndex) -> Vec<String> {
        let mut lines: Vec<String> = index
            .files()
            .map(|file| {
                format!(
                    "{}\n  declarations {:?}\n  occurrences {:?}\n  requests {:?}\n  readers {:?}",
                    file.display(),
                    index.declarations_in(file),
                    index.occurrences_in(file),
                    index.requests_in(file),
                    index.readers(file),
                )
            })
            .collect();
        lines.extend(
            index
                .sole_kinds()
                .map(|(file, kind)| format!("{} is {kind:?}", file.display())),
        );
        lines.sort();
        lines.push(format!("{} with errors", index.files_with_errors()));
        lines
    }

    /// Asserts that the loaded index of `dir` holds what a cold build holds,
    /// after the edit `step` names, and returns the loaded workspace.
    fn agrees(dir: &TempDir, step: &str) -> Workspace {
        let loaded = loaded(dir);
        let cold = nvs_lsp::workspace(dir.root());
        assert_eq!(
            rendered(loaded.index()),
            rendered(cold.index()),
            "after {step}, the loaded index differs from a cold build"
        );
        loaded
    }

    /// Whether any file of `index` has a use of `symbol`.
    fn uses(index: &SymbolIndex, symbol: &str) -> bool {
        index.files().any(|file| {
            index
                .occurrences_in(file)
                .iter()
                .any(|used| &*used.symbol == symbol)
        })
    }

    /// Sets the modification time of `name` in `dir` an hour ahead, so it is
    /// never older than a load's read and the index records no stamp for it.
    /// A file written in the same tick of the clock as the read is that case.
    fn modified_ahead(dir: &TempDir, name: &str) {
        let ahead = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(dir.at(name))
            .and_then(|file| file.set_modified(ahead))
            .expect("a scratch file takes a modification time");
    }

    /// Writes `text` to `name` in `dir` and gives the file back the
    /// modification time it had.
    fn write_keeping_the_time(dir: &TempDir, name: &str, text: &str) {
        let path = dir.at(name);
        let before = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .expect("a scratch file has a modification time");
        dir.write(name, text);
        fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_modified(before))
            .expect("a scratch file takes a modification time");
    }

    /// The `twice` edit of `lib/Framework/Part1.nvs`: its call to `value`
    /// becomes a call to `twice`, at the same size.
    fn calls_twice() -> String {
        part(1).replace("return $other->value($n);", "return $other->twice($n);")
    }

    /// Every kind of edit, one after another: a body, a signature, a file
    /// added, deleted and moved, an ignore file, `nvs.toml`, an extension
    /// pinned and then changed, and new content at the old size and time of a
    /// file whose time is not older than the load's read.
    #[test]
    fn a_loaded_index_answers_as_a_cold_build_after_every_kind_of_edit() {
        let dir = tree("never-stale-every-edit");
        agrees(&dir, "the first call");
        assert!(index_file(&dir).is_file(), "the first call saves the index");

        dir.write(
            "lib/Framework/Part2.nvs",
            &part(2).replace("$n + 2", "$n + 20"),
        );
        agrees(&dir, "a body edit");

        dir.write(
            "lib/Framework/Part3.nvs",
            &part(3).replace(
                "function value(int $n)",
                "function value(int $n, int $m = 0)",
            ),
        );
        agrees(&dir, "a signature edit");

        dir.write(
            "Blog/src/Extra.nvs",
            "<?nvs\nnamespace Blog;\n\nclass Extra\n{\n    public function more(): int\n    {\n        \
             return (new \\Framework\\Part0())->value(1);\n    }\n}\n",
        );
        agrees(&dir, "a file added");

        fs::remove_file(dir.at("Blog/src/Extra.nvs")).expect("a scratch file is deleted");
        agrees(&dir, "a file deleted");

        fs::rename(dir.at("Shop/src/Home.nvs"), dir.at("Shop/src/Start.nvs"))
            .expect("a scratch file is moved");
        agrees(&dir, "a file moved");

        dir.write(".gitignore", "tools/\n");
        let ignored = agrees(&dir, "an ignore file");
        assert!(
            !ignored
                .index()
                .files()
                .any(|file| file.ends_with("script.nvs")),
            "an ignored program leaves the index"
        );

        dir.write("nvs.toml", "# The tree has no settings.\n");
        agrees(&dir, "an edit to nvs.toml");

        dir.write("ledger.nvs", "<?nvs\nShop\\Ledger::echoInt(7);\n");
        let pinned = super::work_per_file::ledger(&dir);
        dir.write("nvs.toml", &pinned);
        let with = agrees(&dir, "an extension pinned");
        assert!(
            uses(with.index(), "Shop\\Ledger::echoInt"),
            "the pinned extension resolves its function"
        );

        let mut bytes = fs::read(dir.at("shop.nvsx")).expect("the extension");
        bytes.push(0);
        fs::write(dir.at("shop.nvsx"), &bytes).expect("a writable scratch file");
        let without = agrees(&dir, "an extension changed");
        assert!(
            !uses(without.index(), "Shop\\Ledger::echoInt"),
            "an extension that no longer matches its pin resolves nothing"
        );

        modified_ahead(&dir, "lib/Framework/Part1.nvs");
        agrees(&dir, "a time moved ahead");
        write_keeping_the_time(&dir, "lib/Framework/Part1.nvs", &calls_twice());
        let last = agrees(&dir, "new content at the old size and time");
        assert!(
            uses(last.index(), "Framework\\Part2::twice"),
            "the edit at the old size and time is indexed"
        );
    }

    /// A file whose time is not older than the load that read it, written with
    /// new content of the old size and given back its time, is read, hashed
    /// and analysed again. The index recorded no stamp for it.
    #[test]
    fn a_file_changed_in_the_tick_its_load_read_it_is_analysed_again() {
        let dir = tree("never-stale-same-stamp");
        modified_ahead(&dir, "lib/Framework/Part1.nvs");
        drop(loaded(&dir));
        let before = fs::read_to_string(dir.at("lib/Framework/Part1.nvs")).expect("a scratch file");
        let edited = calls_twice();
        assert_eq!(before.len(), edited.len(), "the edit keeps the size");
        write_keeping_the_time(&dir, "lib/Framework/Part1.nvs", &edited);

        let after = agrees(&dir, "new content at the old size and time");
        assert!(
            after.index().work().checked > 0,
            "the changed file is analysed"
        );
        assert!(
            uses(after.index(), "Framework\\Part2::twice"),
            "the new call is indexed"
        );
    }

    /// An edit to `nvs.toml` discards the index file, so every entry is
    /// analysed again, as in a cold build.
    #[test]
    fn a_changed_configuration_input_is_analysed_again() {
        let dir = tree("never-stale-config");
        let first = loaded(&dir);
        let files = first.index().len();
        drop(first);
        write_keeping_the_time(&dir, "nvs.toml", "#\n");

        let after = agrees(&dir, "an edit to nvs.toml");
        assert!(
            after.index().work().checked >= files,
            "{} bodies checked after an edit to nvs.toml, for {files} files",
            after.index().work().checked
        );
    }

    /// A load of a tree that did not change since the last save keeps every
    /// entry, and parses and checks nothing.
    #[test]
    fn a_content_checked_load_of_an_unchanged_tree_analyses_nothing() {
        let dir = tree("never-stale-unchanged");
        let first = loaded(&dir);
        assert!(
            first.index().work().checked > 0,
            "the first call analyses the tree"
        );
        drop(first);
        let saved = fs::read(index_file(&dir)).expect("the first call saves the index");

        let again = agrees(&dir, "no edit");
        let work = again.index().work();
        assert_eq!(
            (work.parsed, work.checked),
            (0, 0),
            "a load of an unchanged tree analysed files"
        );
        assert_eq!(
            fs::read(index_file(&dir)).expect("the index file"),
            saved,
            "a call that analysed nothing does not write the index again"
        );
    }

    /// The live bytes `index` frees when it is dropped, after the long
    /// idle's compact.
    fn compacted_bytes(mut index: SymbolIndex) -> isize {
        index.compact();
        let before = nvs_runtime::budget::live_bytes();
        drop(index);
        before - nvs_runtime::budget::live_bytes()
    }

    /// An index whose records an analysis built and the same index read back
    /// from its file hold the same live bytes once compacted. A built record
    /// keeps the room its lists grew, and a decoded one keeps none, so before
    /// the compact shrank each record a warm start rested higher for every
    /// file it opened.
    #[test]
    fn a_built_and_a_loaded_index_hold_the_same_bytes_once_compacted() {
        let dir = tree("never-stale-compacted");
        let documents = Documents::new();
        let built = SymbolIndex::build(&documents, CheckScope::Workspace, Some(dir.root()));
        assert!(built.work().checked > 0, "the build analyses the tree");
        fs::create_dir_all(dir.at("index")).expect("the index folder is made");
        built
            .save_to(&index_file(&dir), dir.root())
            .expect("the index file is written");
        let loaded = SymbolIndex::load_from(
            &documents,
            CheckScope::Workspace,
            Some(dir.root()),
            &index_file(&dir),
        );
        assert_eq!(
            rendered(&loaded),
            rendered(&built),
            "the loaded index holds what the built one holds"
        );
        assert_eq!(
            (loaded.work().parsed, loaded.work().checked),
            (0, 0),
            "every record of the loaded index was read from its file"
        );
        // The documents' parse cache shares each built record's surface rows,
        // so it goes first: the index then holds what it alone keeps.
        drop(documents);
        let built = compacted_bytes(built);
        let loaded = compacted_bytes(loaded);
        assert_eq!(
            built, loaded,
            "a built index holds {built} bytes and a loaded one {loaded} once compacted"
        );
    }
}
