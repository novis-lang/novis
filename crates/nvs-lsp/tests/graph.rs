//! The change graph (`rule:ide/one-change-graph-answers-every-caller`): a
//! change marks its file and computes nothing, and a request checks again only
//! the files whose recorded reads moved.
//!
//! Every test counts, and none times (`rule:testing/perf-two-mechanisms`).
//! A request is one analysis of the program's entry with no file left out, as
//! `nvs check` and a compile run it. The tree is generated: a program `Blog`
//! over a library `lib/Framework/` of four classes, each of whose `next` calls
//! the following class's `value`. So `Part3` is the one reader of
//! `Part0::value`, and `Blog/src/Home.nvs` reads `Part0::next`.

use std::path::{Path, PathBuf};

use nvs_lsp::graph::{Read, Recomputed};
use nvs_lsp::{Documents, analyse_file};
use nvs_test::temp::TempDir;

/// The library's size.
const LIBRARY: usize = 4;

/// The text of `Framework\Part{n}`. `signature` is its `value` method's
/// parameter list, `add` the number its body adds, and `extra` a member
/// written after the others.
fn part(n: usize, signature: &str, add: usize, extra: &str) -> String {
    let next = (n + 1) % LIBRARY;
    format!(
        "<?nvs\nnamespace Framework;\n\nclass Part{n}\n{{\n    \
         public function value({signature}): int\n    {{\n        return $n + {add};\n    }}\n\n    \
         public function next(int $n): int\n    {{\n        Part{next} $other = new Part{next}();\n        \
         return $other->value($n) + 1;\n    }}\n{extra}}}\n"
    )
}

/// `Part0` as the tree writes it at first.
fn first() -> String {
    part(0, "int $n", 0, "")
}

fn tree(name: &str) -> TempDir {
    let dir = TempDir::new(nvs_repo::scratch(&format!("lsp-graph-{name}")));
    for n in 0..LIBRARY {
        dir.write(
            &format!("lib/Framework/Part{n}.nvs"),
            &part(n, "int $n", n, ""),
        );
    }
    dir.write(
        "Blog/main.nvs",
        "<?nvs\nautoload('../lib/Framework', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\
         autoload('./src', {prefix: 'Blog', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse Blog\\Home;\n\n\
         Home $home = new Home();\necho $home->total(3), \"\\n\";\n",
    );
    dir.write(
        "Blog/src/Home.nvs",
        "<?nvs\nnamespace Blog;\n\nuse Framework\\Part0;\n\n\
         class Home\n{\n    public function total(int $n): int\n    {\n        \
         Part0 $part = new Part0();\n        Helper $helper = new Helper();\n        \
         return $part->next($n) + $helper->twice($n);\n    }\n}\n",
    );
    dir.write(
        "Blog/src/Helper.nvs",
        "<?nvs\nnamespace Blog;\n\nuse Framework\\Part1;\n\n\
         class Helper\n{\n    public function twice(int $n): int\n    {\n        \
         Part1 $part = new Part1();\n        return $part->value($n) * 2;\n    }\n}\n",
    );
    dir
}

/// A tree, a store, and the first request over the whole program.
fn settled(name: &str) -> (TempDir, Documents) {
    let dir = tree(name);
    let documents = Documents::new();
    let first = request(&documents, &dir);
    assert_eq!(
        first.len(),
        LIBRARY + 3,
        "the first request checks every file of the program once: {first:?}"
    );
    assert!(
        first.iter().all(|file| file.why.is_none()),
        "the first request had no output to keep: {first:?}"
    );
    (dir, documents)
}

/// Analyses `Blog/main.nvs` and gives what the request checked again.
fn request(documents: &Documents, dir: &TempDir) -> Vec<Recomputed> {
    let analysed = analyse_file(documents, &dir.at("Blog/main.nvs"), 1)
        .expect("the program's entry is on disk");
    let diagnostics: Vec<String> = analysed
        .diags
        .iter()
        .filter(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    assert!(
        diagnostics.is_empty(),
        "the tree has errors: {diagnostics:?}"
    );
    documents.recomputed()
}

/// The file names of `recomputed`, sorted.
fn names(recomputed: &[Recomputed]) -> Vec<String> {
    let mut out: Vec<String> = recomputed
        .iter()
        .map(|file| {
            file.path
                .as_deref()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    out.sort_unstable();
    out
}

/// Writes `text` as `Part0` and marks it, as the editor or a watcher does.
fn change(documents: &Documents, dir: &TempDir, text: &str) {
    dir.write("lib/Framework/Part0.nvs", text);
    documents.mark(&dir.at("lib/Framework/Part0.nvs"));
}

/// `Part0` checked again for its own text and for nothing else.
fn only_part0_for_its_text(recomputed: &[Recomputed]) {
    assert_eq!(
        recomputed.len(),
        1,
        "only the changed file is checked again: {recomputed:?}"
    );
    assert_eq!(names(recomputed), ["Part0.nvs"], "{recomputed:?}");
    assert_eq!(recomputed[0].why, Some(Read::Text), "{recomputed:?}");
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().expect("the file is on disk")
}

#[test]
fn a_change_marks_its_file_and_computes_nothing() {
    let (dir, documents) = settled("marks");
    let parsed = documents.parsed();
    change(&documents, &dir, &part(0, "int $n", 100, ""));
    assert_eq!(
        documents.marked(),
        [canonical(&dir.at("lib/Framework/Part0.nvs"))],
        "the change marks its own file and no other"
    );
    assert_eq!(documents.parsed(), parsed, "a mark parses nothing");

    let recomputed = request(&documents, &dir);
    assert!(
        documents.marked().is_empty(),
        "the request that loads the file clears its mark"
    );
    assert_eq!(
        documents.parsed() - parsed,
        1,
        "the request parses the marked file once"
    );
    only_part0_for_its_text(&recomputed);
}

#[test]
fn an_unchanged_read_keeps_its_result() {
    let (dir, documents) = settled("unchanged");
    let parsed = documents.parsed();
    let recomputed = request(&documents, &dir);
    assert!(
        recomputed.is_empty(),
        "a request over an unchanged tree checks nothing: {recomputed:?}"
    );
    assert_eq!(documents.parsed(), parsed, "and parses nothing");
}

#[test]
fn a_body_edit_recomputes_its_own_file_and_reaches_no_reader() {
    let (dir, documents) = settled("body");
    let parsed = documents.parsed();
    change(&documents, &dir, &part(0, "int $n", 100, ""));
    let recomputed = request(&documents, &dir);
    assert_eq!(documents.parsed() - parsed, 1, "one file is parsed");
    only_part0_for_its_text(&recomputed);
}

/// The last check's lists name the files it checked again, and which files
/// those are depends on timing. A settled graph keeps neither list, so its
/// live heap does not depend on which check ran last.
#[test]
fn a_settle_frees_the_last_checks_lists() {
    let (dir, documents) = settled("settle-lists");
    change(&documents, &dir, &part(0, "int $n", 100, ""));
    let recomputed = request(&documents, &dir);
    only_part0_for_its_text(&recomputed);
    let path = recomputed[0]
        .path
        .as_ref()
        .map_or(0, |path| path.as_os_str().len());
    drop(recomputed);

    let before = nvs_runtime::budget::live_bytes();
    documents.settled(|_| true);
    let freed = before - nvs_runtime::budget::live_bytes();
    let least = isize::try_from(std::mem::size_of::<Recomputed>() + path).expect("small");
    assert!(
        freed >= least,
        "the settle frees the list of the file checked again: {freed} bytes, at least {least}"
    );
    assert!(documents.recomputed().is_empty());

    let before = nvs_runtime::budget::live_bytes();
    documents.settled(|_| true);
    assert_eq!(
        nvs_runtime::budget::live_bytes(),
        before,
        "a second settle has nothing left to free"
    );
}

#[test]
fn a_surface_edit_recomputes_only_the_files_whose_read_rows_moved() {
    let (dir, documents) = settled("surface");
    let parsed = documents.parsed();
    change(&documents, &dir, &part(0, "int $n, int $m = 0", 0, ""));
    let recomputed = request(&documents, &dir);
    assert_eq!(documents.parsed() - parsed, 1, "one file is parsed");
    assert_eq!(
        names(&recomputed),
        ["Part0.nvs", "Part3.nvs"],
        "the changed file and the one reader of `Part0::value` are checked again: \
         {recomputed:?}"
    );
    for file in &recomputed {
        match &file.why {
            Some(Read::Text) => {}
            Some(Read::Used(name)) => assert!(
                name.ends_with("Part0::value"),
                "a reader is checked again for the row that moved: {file:?}"
            ),
            other => panic!("a file was checked again for {other:?}: {file:?}"),
        }
    }
}

#[test]
fn a_row_that_moved_back_keeps_every_reader() {
    let (dir, documents) = settled("moved-back");
    let parsed = documents.parsed();
    change(&documents, &dir, &part(0, "int $n, int $m = 0", 0, ""));
    change(&documents, &dir, &part(0, "int $n", 100, ""));
    assert_eq!(
        documents.marked().len(),
        1,
        "two changes to one file are one mark"
    );
    let recomputed = request(&documents, &dir);
    assert_eq!(documents.parsed() - parsed, 1, "one file is parsed, once");
    only_part0_for_its_text(&recomputed);

    change(&documents, &dir, &first());
    only_part0_for_its_text(&request(&documents, &dir));
}

#[test]
fn a_rebuild_of_the_type_table_never_blocks_a_request() {
    let (dir, documents) = settled("rebuild");
    documents.settled(|_| true);
    let settled = documents.interner_len();
    assert!(settled > 0, "the tree interned its own classes");
    let mut n: usize = 0;
    while !documents.rebuilding() {
        n += 1;
        assert!(
            n < 512,
            "the interner went from {settled} to {} types and no rebuild started",
            documents.interner_len()
        );
        // Each edit declares an array type nine levels deep in a body of
        // `Part0`. Which inner levels may be `null` spells `n` in binary, so
        // no edit before it wrote the type, and the interner gains one.
        let ty = (0..8).fold("int".to_owned(), |inner, bit| {
            let null = if n >> bit & 1 == 1 { "?" } else { "" };
            format!("{null}array<{inner}>")
        });
        let deep = format!(
            "\n    public function deep(): int\n    {{\n        ?array<{ty}> $d = null;\n        \
             return 1;\n    }}\n"
        );
        change(&documents, &dir, &part(0, "int $n", 0, &deep));
        let recomputed = request(&documents, &dir);
        assert_eq!(
            names(&recomputed),
            ["Part0.nvs"],
            "the request checks the edited file alone, also the one that starts a rebuild: \
             {recomputed:?}"
        );
    }
    assert_eq!(
        documents.interner_rebuilds(),
        0,
        "the graph moves to the new table only once the rebuild is checked into"
    );
    let unchanged = request(&documents, &dir);
    assert!(
        unchanged.is_empty(),
        "a request during the rebuild reads the current table and checks nothing: {unchanged:?}"
    );
    assert_eq!(
        documents.rebuild(),
        LIBRARY + 3,
        "the rebuild checks every file of the program once, outside any request"
    );
    assert_eq!(documents.interner_rebuilds(), 1, "and moves in one step");
    assert!(!documents.rebuilding());
    let after = request(&documents, &dir);
    assert!(
        after.is_empty(),
        "the request after the move finds every output in the new table: {after:?}"
    );
    change(&documents, &dir, &first());
    only_part0_for_its_text(&request(&documents, &dir));
}

#[test]
fn a_new_method_reaches_no_reader_of_the_classs_other_members() {
    let (dir, documents) = settled("new-method");
    change(
        &documents,
        &dir,
        &part(
            0,
            "int $n",
            0,
            "\n    public function extra(): int\n    {\n        return 1;\n    }\n",
        ),
    );
    only_part0_for_its_text(&request(&documents, &dir));
}

/// The signature parts collected and the folds made since `before`.
fn signature_work(documents: &Documents, before: (usize, usize)) -> (usize, usize) {
    let (parts, folds) = documents.signature_work();
    (parts - before.0, folds - before.1)
}

#[test]
fn a_body_edit_collects_only_its_own_files_signature_part_and_folds_nothing() {
    let (dir, documents) = settled("signature-body");
    assert_eq!(
        documents.signature_work(),
        (LIBRARY + 3, 1),
        "the first request collects every file's part once and folds them once"
    );
    let before = documents.signature_work();
    assert!(request(&documents, &dir).is_empty());
    assert_eq!(
        signature_work(&documents, before),
        (0, 0),
        "an unchanged tree collects and folds nothing"
    );

    // The body edit moves the offsets of the members below it, so the
    // edited file's own part is collected again. No other part is, and the
    // part has the shape it had, so nothing is folded.
    let before = documents.signature_work();
    change(&documents, &dir, &part(0, "int $n", 100, ""));
    only_part0_for_its_text(&request(&documents, &dir));
    assert_eq!(signature_work(&documents, before), (1, 0));
}

/// The class-graph parts resolved and the folds made since `before`.
fn class_graph_work(documents: &Documents, before: (usize, usize)) -> (usize, usize) {
    let (parts, folds) = documents.class_graph_work();
    (parts - before.0, folds - before.1)
}

#[test]
fn a_body_edit_resolves_no_class_graph_part() {
    let (dir, documents) = settled("class-graph-body");
    // Every library file and both of the program's classes declare a class.
    // The entry declares none, so it has no part.
    assert_eq!(
        documents.class_graph_work(),
        (LIBRARY + 2, 1),
        "the first request resolves every file's part once and folds them once"
    );
    let before = documents.class_graph_work();
    assert!(request(&documents, &dir).is_empty());
    assert_eq!(
        class_graph_work(&documents, before),
        (0, 0),
        "an unchanged tree resolves and folds nothing"
    );

    // The body edit moves the spans of the links below it, so the file's
    // links are collected again. They resolve to what the kept part has, so
    // no part is resolved and the kept graph is the result.
    let before = documents.class_graph_work();
    change(&documents, &dir, &part(0, "int $n", 100, ""));
    only_part0_for_its_text(&request(&documents, &dir));
    assert_eq!(class_graph_work(&documents, before), (0, 0));

    // A new parent is a link, so the file's part is resolved again and the
    // parts are folded once.
    let before = documents.class_graph_work();
    change(
        &documents,
        &dir,
        &part(0, "int $n", 100, "").replace("class Part0", "class Part0 extends Part1"),
    );
    request(&documents, &dir);
    assert_eq!(class_graph_work(&documents, before), (1, 1));
}

/// `Blog\Helper` with one route, whose path is `path`, and one link to it.
fn routed_helper(path: &str) -> String {
    format!(
        "<?nvs\nnamespace Blog;\n\nuse Framework\\Part1;\n\n\
         class Helper\n{{\n    public function twice(int $n): int\n    {{\n        \
         Part1 $part = new Part1();\n        return $part->value($n) * 2;\n    }}\n\n    \
         #[Core\\Route(path: '{path}', method: Core\\Http\\Method::Get)]\n    \
         #[Core\\Access(allow: Core\\Audience::Public)]\n    \
         public function page(): string\n    {{\n        return 'twice';\n    }}\n\n    \
         public function link(): string\n    {{\n        \
         return Core\\Router::url(Helper::page);\n    }}\n}}\n"
    )
}

/// Writes `text` as `Blog\Helper` and marks it.
fn change_helper(documents: &Documents, dir: &TempDir, text: &str) {
    dir.write("Blog/src/Helper.nvs", text);
    documents.mark(&dir.at("Blog/src/Helper.nvs"));
}

/// The kept tables' folds, and the entry's unused-`use` and copy warnings
/// computed, so far.
type Tables = (nvs_types::partial::TableFolds, (usize, usize));

fn tables(documents: &Documents) -> Tables {
    (documents.table_work(), documents.warning_work())
}

/// The kept tables' folds since `before`: the route and command tables'
/// passes, the files whose links were resolved, the codec passes, and the
/// times the entry's unused-`use` and copy warnings were computed.
fn table_work(documents: &Documents, before: Tables) -> (usize, usize, usize, usize, usize, usize) {
    let (now, (uses, copies)) = tables(documents);
    let (then, (uses_then, copies_then)) = before;
    (
        now.routes - then.routes,
        now.commands - then.commands,
        now.links - then.links,
        now.codecs - then.codecs,
        uses - uses_then,
        copies - copies_then,
    )
}

#[test]
fn a_body_edit_folds_no_whole_program_table() {
    let (dir, documents) = settled("tables-body");
    change_helper(&documents, &dir, &routed_helper("/twice"));
    request(&documents, &dir);
    let before = tables(&documents);
    assert!(request(&documents, &dir).is_empty());
    assert_eq!(
        table_work(&documents, before),
        (0, 0, 0, 0, 0, 0),
        "an unchanged tree folds no table, resolves no link and computes no warning"
    );

    // The body edit walks `Part0` again. Its rows of every table are the
    // rows it had, so no table's passes run. `Helper`'s link reads nothing
    // the edit moved, so it is not resolved again. The edit moves no
    // declaration and no codec call, so the codec passes do not run. The
    // entry's text and every row hold, so its unused-`use` warnings are
    // kept. Its copy warnings read every body, so they are computed once.
    let before = tables(&documents);
    change(&documents, &dir, &part(0, "int $n", 100, ""));
    only_part0_for_its_text(&request(&documents, &dir));
    assert_eq!(table_work(&documents, before), (0, 0, 0, 0, 0, 1));
}

#[test]
fn a_route_edit_folds_only_the_route_table() {
    let (dir, documents) = settled("tables-route");

    // A new route moves `Helper`'s rows of the route table. `Helper` is the
    // one file with a link, and its link is new. The link's reference also
    // moves the order the program loads its files in, which every table's
    // key has, so the command table is not counted here.
    let before = tables(&documents);
    change_helper(&documents, &dir, &routed_helper("/twice"));
    request(&documents, &dir);
    let (routes, _, links, _, _, _) = table_work(&documents, before);
    assert_eq!((routes, links), (1, 1));

    // A route's new path moves the route table, and the one link that
    // reads the route is resolved again. The codec passes run again on any
    // moved declaration, and a route's attribute is part of one. A moved
    // row computes the entry's unused-`use` warnings once, and a moved
    // text its copy warnings once.
    let before = tables(&documents);
    change_helper(&documents, &dir, &routed_helper("/double"));
    request(&documents, &dir);
    assert_eq!(table_work(&documents, before), (1, 0, 1, 1, 1, 1));
}

/// A program whose entry has copy and form warnings that read the bodies of
/// the files it requires: `Cart::noted` changes a list the property still
/// reads, and two filters call `Prices`, whose bodies decide the form. `labels.nvs` has one function that nothing lends to
/// and no form reads.
fn warned(name: &str) -> TempDir {
    let dir = TempDir::new(nvs_repo::scratch(&format!("lsp-graph-{name}")));
    dir.write(
        "lists.nvs",
        "<?nvs\nfinal class Lists {\n    public static function add(array<int> $items, int $x): \
         array<int> {\n        $items[] = $x;\n        Lists::check($x);\n        return $items;\n\
         \x20   }\n\n    private static function check(int $x): void {\n        if ($x > 5) {\n\
         \x20           throw new LogicError('too big');\n        }\n    }\n}\n",
    );
    dir.write(
        "prices.nvs",
        "<?nvs\nfinal class Prices {\n    public static function double(int $price): int {\n\
         \x20       return $price * 2;\n    }\n\n    public static function isSmall(int $price): \
         bool {\n        return $price < 10;\n    }\n}\n",
    );
    dir.write(
        "labels.nvs",
        "<?nvs\nfinal class Labels {\n    public static function title(): string {\n\
         \x20       return 'shop';\n    }\n}\n",
    );
    dir.write(
        "app.nvs",
        "<?nvs\nrequire './lists.nvs';\nrequire './prices.nvs';\nrequire './labels.nvs';\n\n\
         final class Cart {\n    public array<int> $items = [];\n    public array<int> \
         $notes = [];\n\n    public function put(int $x): void {\n        $this->items = \
         Lists::add($this->items, $x);\n    }\n\n    public function note(int $x): void {\n\
         \x20       $this->notes = $this->noted($this->notes, $x);\n    }\n\n    public function \
         noted(array<int> $notes, int $x): array<int> {\n        $notes[] = $x;\n        echo \
         Core\\Arr::count($this->notes);\n        return $notes;\n    }\n}\n\n\
         final class Shop {\n    public static function firstLarge(array<int> $prices): \
         int {\n        return Core\\Arr::first(Core\\Arr::filter($prices, fn(int $price): bool \
         => Prices::double($price) > 10)) ?? 0;\n    }\n\n    public static function \
         firstSmall(array<int> $prices): int {\n        return Core\\Arr::first(Core\\Arr::\
         filter($prices, fn(int $price): bool => Prices::isSmall($price))) ?? 0;\n    }\n\n\
         \x20   public static function firstCheap(array<int> $prices): int {\n        return \
         Core\\Arr::first(Core\\Arr::filter($prices, fn(int $price): bool => $price < 10)) ?? \
         0;\n    }\n}\n\nvar $cart = new Cart();\n$cart->put(3);\n$cart->note(4);\n\
         echo Shop::firstLarge([1, 2, 30]);\necho Shop::firstSmall([1, 2, 30]);\n\
         echo Shop::firstCheap([1, 2, 30]);\necho Labels::title();\n",
    );
    dir
}

/// The files `documents` lowered for `app.nvs`'s copy warnings, and those
/// warnings with their code, message and offsets.
fn copy_warned(documents: &Documents, dir: &TempDir) -> (usize, Vec<String>) {
    let analysed =
        analyse_file(documents, &dir.at("app.nvs"), 1).expect("the program's entry is on disk");
    let errors: Vec<&str> = analysed
        .diags
        .iter()
        .filter(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();
    assert!(errors.is_empty(), "the program has errors: {errors:?}");
    let warnings = analysed
        .diags
        .iter()
        .filter(|diagnostic| {
            diagnostic.code.as_ref().is_some_and(|code| {
                ["W1032", "W1033", "W1034", "W1035"].contains(&format!("{code}").as_str())
            })
        })
        .map(|diagnostic| {
            let span = diagnostic.primary_span().map(|span| (span.start, span.end));
            format!("{:?} {} {span:?}", diagnostic.code, diagnostic.message)
        })
        .collect();
    (analysed.work.lowered, warnings)
}

/// `rule:types/a-replaced-value-is-changed-in-place`: after a body edit to a
/// file nothing lends to and no form reads, the editor lowers that file alone
/// for the entry's copy and form warnings and links the other files' parts.
#[test]
fn a_body_edit_lowers_one_file_for_the_copy_warnings() {
    let dir = warned("warnings-body");
    let documents = Documents::new();
    let (cold, first) = copy_warned(&documents, &dir);
    assert_eq!(cold, 4, "every file, the first time");
    for code in ["W1032", "W1034"] {
        assert!(
            first.iter().any(|warning| warning.contains(code)),
            "the entry warns {code}: {first:?}"
        );
    }
    assert_eq!(
        copy_warned(&documents, &dir),
        (0, first.clone()),
        "an unchanged tree lowers nothing"
    );
    dir.write(
        "labels.nvs",
        "<?nvs\nfinal class Labels {\n    public static function title(): string {\n\
         \x20       return 'the shop';\n    }\n}\n",
    );
    documents.mark(&dir.at("labels.nvs"));
    assert_eq!(
        copy_warned(&documents, &dir),
        (1, first),
        "the edited file alone, with the same warnings"
    );
}

/// `rule:types/a-replaced-value-is-changed-in-place`: after every kind of
/// edit, the warnings the editor gives from its kept parts are the ones a
/// lowering of the whole program gives.
#[test]
fn the_copy_warnings_from_parts_equal_a_whole_lowering_after_every_kind_of_edit() {
    let dir = warned("warnings-kinds");
    let documents = Documents::new();
    copy_warned(&documents, &dir);
    let edits: [(&str, &str, &str); 7] = [
        ("labels.nvs", "'shop'", "'the shop'"),
        ("prices.nvs", "$price * 2", "$price * 3"),
        (
            "prices.nvs",
            "final class Prices {",
            "final class Prices {\n    // Prices.",
        ),
        ("lists.nvs", "$x > 5", "$x > 50"),
        ("app.nvs", "$price < 10)) ?? 0", "$price < 20)) ?? 0"),
        (
            "app.nvs",
            "$notes[] = $x;\n",
            "$notes[] = $x;\n        $notes[] = $x;\n",
        ),
        (
            "prices.nvs",
            "    public static function isSmall",
            "    public static function triple(int $price): int {\n        return $price * 3;\n\
             \x20   }\n\n    public static function isSmall",
        ),
    ];
    for (at, (file, from, to)) in edits.into_iter().enumerate() {
        let path = dir.at(file);
        let text = std::fs::read_to_string(&path).expect("the file to edit reads");
        assert!(text.contains(from), "edit {at} finds `{from}` in {file}");
        dir.write(file, &text.replacen(from, to, 1));
        documents.mark(&path);
        let (_, parts) = copy_warned(&documents, &dir);
        let (whole, fresh) = copy_warned(&Documents::new(), &dir);
        assert_eq!(whole, 4, "a fresh analysis lowers every file");
        assert_eq!(
            parts, fresh,
            "edit {at} to {file} warns as a whole lowering"
        );
    }
}

#[test]
fn a_member_edit_rebuilds_only_its_own_files_signature_part() {
    let (dir, documents) = settled("signature-member");

    // `Part3` reads `Part0::value` in a body, and its own signatures read
    // nothing of `Part0`, so its part is kept.
    let before = documents.signature_work();
    change(&documents, &dir, &part(0, "int $n, int $m = 0", 0, ""));
    let recomputed = request(&documents, &dir);
    assert_eq!(
        names(&recomputed),
        ["Part0.nvs", "Part3.nvs"],
        "{recomputed:?}"
    );
    assert_eq!(
        signature_work(&documents, before),
        (1, 0),
        "a changed parameter list keeps every method's name and body, so the part is put in \
         place of the old one"
    );

    // A new method changes which methods a class declares, which the passes
    // over the whole program read, so the parts are folded once.
    let before = documents.signature_work();
    change(
        &documents,
        &dir,
        &part(
            0,
            "int $n, int $m = 0",
            0,
            "\n    public function extra(): int\n    {\n        return 1;\n    }\n",
        ),
    );
    only_part0_for_its_text(&request(&documents, &dir));
    assert_eq!(signature_work(&documents, before), (1, 1));
}

/// Writes `programs` more programs beside `Blog`, each an entry and one class
/// over the same library, and gives their entries' paths, `Blog`'s first.
fn more_programs(dir: &TempDir, programs: usize) -> Vec<PathBuf> {
    let mut entries = vec![dir.at("Blog/main.nvs")];
    for n in 0..programs {
        let part = n % LIBRARY;
        dir.write(
            &format!("Shop{n}/main.nvs"),
            &format!(
                "<?nvs\nautoload('../lib/Framework', {{prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true}});\n\
                 autoload('./src', {{prefix: 'Shop{n}', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true}});\n\nuse Shop{n}\\Cart;\n\n\
                 Cart $cart = new Cart();\necho $cart->total(2), \"\\n\";\n"
            ),
        );
        dir.write(
            &format!("Shop{n}/src/Cart.nvs"),
            &format!(
                "<?nvs\nnamespace Shop{n};\n\nuse Framework\\Part{part};\n\n\
                 class Cart\n{{\n    public function total(int $n): int\n    {{\n        \
                 Part{part} $part = new Part{part}();\n        return $part->next($n);\n    }}\n}}\n"
            ),
        );
        entries.push(dir.at(&format!("Shop{n}/main.nvs")));
    }
    entries
}

/// A warm start settles before it has checked almost anything, and then checks
/// each program as a file of it is opened. Types those first checks add are
/// the project's, not an edit's, so they start no rebuild of the type table,
/// however far past twice the first settle's size they take it.
#[test]
fn files_checked_for_the_first_time_start_no_rebuild() {
    const PROGRAMS: usize = 60;
    let dir = tree("first-checks");
    let entries = more_programs(&dir, PROGRAMS);
    // Each `Cart` also declares an array of itself eight levels deep, so its
    // program's first check interns nine types no other program has.
    for n in 0..PROGRAMS {
        let deep = (0..8).fold("Cart".to_owned(), |inner, _| format!("array<{inner}>"));
        dir.write(
            &format!("Shop{n}/src/Cart.nvs"),
            &format!(
                "<?nvs\nnamespace Shop{n};\n\nclass Cart\n{{\n    \
                 public function total(int $n): int\n    {{\n        \
                 ?{deep} $deep = null;\n        return $n;\n    }}\n}}\n"
            ),
        );
    }
    let documents = Documents::new();
    analyse_file(&documents, &entries[0], 1).expect("the entry is on disk");
    documents.settled(|_| true);
    let settled = documents.interner_len();
    assert!(settled > 0, "the tree interned its own classes");
    let mut doubled = false;
    for entry in &entries[1..] {
        analyse_file(&documents, entry, 1).expect("the entry is on disk");
        assert!(
            !documents.rebuilding(),
            "{} first checks took the interner from {settled} to {} types and started a rebuild",
            entry.display(),
            documents.interner_len()
        );
        doubled |= documents.interner_len() > 2 * settled;
    }
    assert!(
        doubled,
        "{PROGRAMS} programs took the interner from {settled} to only {} types",
        documents.interner_len()
    );
    assert_eq!(documents.interner_rebuilds(), 0);
}

#[test]
fn a_whole_tree_check_of_many_entries_checks_each_body_once() {
    const PROGRAMS: usize = 5;
    let dir = tree("many-entries");
    let entries = more_programs(&dir, PROGRAMS);
    let documents = Documents::new();
    let mut checked: Vec<PathBuf> = Vec::new();
    for entry in &entries {
        let analysed = analyse_file(&documents, entry, 1).expect("the entry is on disk");
        let errors: Vec<&str> = analysed
            .diags
            .iter()
            .filter(|diagnostic| diagnostic.is_error())
            .map(|diagnostic| diagnostic.message.as_str())
            .collect();
        assert!(errors.is_empty(), "{}: {errors:?}", entry.display());
        checked.extend(
            documents
                .recomputed()
                .into_iter()
                .filter_map(|file| file.path)
                .map(|path| canonical(&path)),
        );
    }
    let files = LIBRARY + 3 + 2 * PROGRAMS;
    let distinct: std::collections::BTreeSet<&PathBuf> = checked.iter().collect();
    assert_eq!(
        distinct.len(),
        files,
        "every file of every program is checked: {checked:?}"
    );
    assert_eq!(
        checked.len(),
        files,
        "each body is checked once, however many entries read it: {checked:?}"
    );
    assert_eq!(
        documents.parsed(),
        files,
        "each file is parsed once, however many entries read it"
    );
}

/// `Blog\CounterTools`: a block that adds `method` to a package's class,
/// `Acme\Shop\Counter`.
fn counter_tools(method: &str) -> String {
    format!(
        "<?nvs\nnamespace Blog;\n\nuse Acme\\Shop\\Counter;\n\nextend Counter as CounterTools {{\n    \
         public function {method}(): int {{\n        return $this->value() * 2;\n    }}\n}}\n"
    )
}

/// The error messages of one request over `Blog/main.nvs`.
fn errors(documents: &Documents, dir: &TempDir) -> Vec<String> {
    analyse_file(documents, &dir.at("Blog/main.nvs"), 1)
        .expect("the program's entry is on disk")
        .diags
        .iter()
        .filter(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| diagnostic.message.clone())
        .collect()
}

/// A file that calls a method an `extend` block in another file adds is
/// checked again when only that block's file changes. Renaming the method
/// gives the caller an error, and renaming it back takes the error away:
/// the caller missed the name in between, and the block's file adds it again.
#[test]
fn an_extend_block_in_another_file_reaches_the_file_that_calls_its_method() {
    let dir = TempDir::new(nvs_repo::scratch("lsp-graph-extend"));
    dir.write(
        "Blog/main.nvs",
        "<?nvs\nautoload('./vendor/acme/shop/src', {prefix: 'Acme\\Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\
         autoload('./src', {prefix: 'Blog', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\n\
         use Blog\\Home;\n\nHome $home = new Home();\necho $home->total(), \"\\n\";\n",
    );
    dir.write(
        "Blog/vendor/acme/shop/src/Counter.nvs",
        "<?nvs\nnamespace Acme\\Shop;\n\nclass Counter\n{\n    public function value(): int\n    {\n        return 1;\n    }\n}\n",
    );
    dir.write(
        "Blog/vendor/acme/shop/package.toml",
        "[package]\nname = 'Acme\\Shop'\n",
    );
    dir.write("Blog/src/CounterTools.nvs", &counter_tools("doubled"));
    dir.write(
        "Blog/src/Home.nvs",
        "<?nvs\nnamespace Blog;\n\nuse Acme\\Shop\\Counter;\nuse Blog\\CounterTools;\n\nclass Home\n{\n    \
         public function total(): int\n    {\n        Counter $counter = new Counter();\n        \
         return $counter->doubled();\n    }\n}\n",
    );
    let documents = Documents::new();
    let tools = dir.at("Blog/src/CounterTools.nvs");
    assert_eq!(errors(&documents, &dir), Vec::<String>::new());

    dir.write("Blog/src/CounterTools.nvs", &counter_tools("tripled"));
    documents.mark(&tools);
    let renamed = errors(&documents, &dir);
    assert!(
        errors(&Documents::new(), &dir)
            .iter()
            .any(|message| message.contains("doubled")),
        "a store with nothing kept reports the lost method"
    );
    assert!(
        renamed.iter().any(|message| message.contains("doubled")),
        "the caller is checked again and names the method it lost: {renamed:?}"
    );

    dir.write("Blog/src/CounterTools.nvs", &counter_tools("doubled"));
    documents.mark(&tools);
    assert_eq!(
        errors(&documents, &dir),
        Vec::<String>::new(),
        "the caller is checked again once the method is back"
    );
}

/// `BlogConfig` as the tree below writes it at first. `size` is a method nobody calls, and
/// `body` is what `label` returns.
fn blog_config(size: &str, body: &str) -> String {
    format!(
        "<?nvs\nclass BlogConfig extends Config\n{{\n    public function label(): string\n    {{\n        \
         return \"{body}\";\n    }}\n\n    public function size({size}): int\n    {{\n        return 1;\n    }}\n}}\n"
    )
}

/// A program over `Config`, whose `name` calls `label` on `$this`, the subclass `BlogConfig`
/// in a file of its own, and `Blog/Extra.nvs` written as `extra`. Each file is required, so
/// `Config.nvs` reads the classes below `Config` and names none of them.
fn below_tree(name: &str, extra: &str) -> (TempDir, Documents) {
    let dir = TempDir::new(nvs_repo::scratch(&format!("lsp-graph-below-{name}")));
    dir.write(
        "Blog/Config.nvs",
        "<?nvs\nabstract class Config\n{\n    public function name(): string\n    {\n        \
         return $this->label();\n    }\n\n    public function label(): string\n    {\n        \
         return \"base\";\n    }\n}\n",
    );
    dir.write("Blog/BlogConfig.nvs", &blog_config("int $n", "blog"));
    dir.write("Blog/Extra.nvs", extra);
    dir.write(
        "Blog/main.nvs",
        "<?nvs\nrequire './Config.nvs';\nrequire './BlogConfig.nvs';\nrequire './Extra.nvs';\n\n\
         echo (new BlogConfig())->name(), \"\\n\";\n",
    );
    let documents = Documents::new();
    let first = request(&documents, &dir);
    assert!(
        first.iter().all(|file| file.why.is_none()),
        "the first request had no output to keep: {first:?}"
    );
    (dir, documents)
}

/// Writes `text` as `file` under `Blog/`, marks it, and gives what the next request checked
/// again.
fn edit_below(documents: &Documents, dir: &TempDir, file: &str, text: &str) -> Vec<Recomputed> {
    let path = format!("Blog/{file}");
    dir.write(&path, text);
    documents.mark(&dir.at(&path));
    request(documents, dir)
}

/// What `Config.nvs` was checked again for in `recomputed`, if it was.
fn config_why(recomputed: &[Recomputed]) -> Option<Option<Read>> {
    recomputed
        .iter()
        .find(|file| {
            file.path
                .as_deref()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "Config.nvs")
        })
        .map(|file| file.why.clone())
}

const NO_SUBCLASS: &str = "<?nvs\nclass Other\n{\n}\n";

const SHOP_CONFIG: &str = "<?nvs\nclass ShopConfig extends Config\n{\n    \
                           public function label(): string\n    {\n        return \"shop\";\n    }\n}\n";

/// A subclass another file adds moves the read of the classes below `Config`, so the file
/// whose call it can reach is checked again for that read.
#[test]
fn a_subclass_another_file_adds_moves_the_read_of_the_classes_below() {
    let (dir, documents) = below_tree("added", NO_SUBCLASS);
    let recomputed = edit_below(&documents, &dir, "Extra.nvs", SHOP_CONFIG);
    assert_eq!(
        config_why(&recomputed),
        Some(Some(Read::Used("Config::<".to_owned()))),
        "{recomputed:?}"
    );
    for file in &recomputed {
        match &file.why {
            Some(Read::Text) => {}
            Some(Read::Used(name)) => assert!(name.ends_with("::<"), "{file:?}"),
            other => panic!("a file was checked again for {other:?}: {file:?}"),
        }
    }
}

/// An edit of a subclass method's body or signature text leaves the read of the classes below
/// `Config` where it was: only the edited file is checked again.
#[test]
fn a_subclass_method_s_body_or_signature_moves_no_read_of_the_classes_below() {
    let (dir, documents) = below_tree("text", NO_SUBCLASS);
    let recomputed = edit_below(
        &documents,
        &dir,
        "BlogConfig.nvs",
        &blog_config("int $n", "blog, again"),
    );
    assert_eq!(names(&recomputed), ["BlogConfig.nvs"], "{recomputed:?}");
    let recomputed = edit_below(
        &documents,
        &dir,
        "BlogConfig.nvs",
        &blog_config("int $n, int $m = 0", "blog, again"),
    );
    assert_eq!(names(&recomputed), ["BlogConfig.nvs"], "{recomputed:?}");
}

/// A `label` a subclass removes or adds, and a `label` that turns abstract or gets a body, moves
/// the read of which classes below `Config` declare `label`. A method under another name moves
/// no read of `Config.nvs`.
#[test]
fn a_subclass_method_added_removed_or_made_abstract_moves_the_read_of_the_classes_below() {
    let moved = Some(Some(Read::Used("Config::<label".to_owned())));
    let (dir, documents) = below_tree("shape", NO_SUBCLASS);
    let more = blog_config("int $n", "blog").replace(
        "\n}\n",
        "\n\n    public function extra(): int\n    {\n        return 2;\n    }\n}\n",
    );
    let recomputed = edit_below(&documents, &dir, "BlogConfig.nvs", &more);
    assert_eq!(
        names(&recomputed),
        ["BlogConfig.nvs"],
        "another name: {recomputed:?}"
    );
    let without_label = "<?nvs\nclass BlogConfig extends Config\n{\n    \
                         public function size(int $n): int\n    {\n        return 1;\n    }\n}\n";
    // `Config.nvs` also used `BlogConfig::label`, the one body its call ran, which sorts first.
    let label_moved = |recomputed: &[Recomputed]| matches!(config_why(recomputed), Some(Some(Read::Used(name))) if name.ends_with("label"));
    let recomputed = edit_below(&documents, &dir, "BlogConfig.nvs", without_label);
    assert!(label_moved(&recomputed), "removed: {recomputed:?}");
    let recomputed = edit_below(
        &documents,
        &dir,
        "BlogConfig.nvs",
        &blog_config("int $n", "blog"),
    );
    assert!(label_moved(&recomputed), "added: {recomputed:?}");

    let abstract_shop = "<?nvs\nabstract class ShopConfig extends Config\n{\n    \
                         abstract public function label(): string;\n}\n";
    let (dir, documents) = below_tree("abstract", abstract_shop);
    let concrete = abstract_shop.replace(
        "abstract public function label(): string;",
        "public function label(): string\n    {\n        return \"shop\";\n    }",
    );
    let recomputed = edit_below(&documents, &dir, "Extra.nvs", &concrete);
    assert_eq!(
        config_why(&recomputed),
        moved,
        "given a body: {recomputed:?}"
    );
    let recomputed = edit_below(&documents, &dir, "Extra.nvs", abstract_shop);
    assert_eq!(
        config_why(&recomputed),
        moved,
        "made abstract: {recomputed:?}"
    );
}

/// What the file `file` was checked again for in `recomputed`, if it was.
fn why_of(recomputed: &[Recomputed], file: &str) -> Option<Option<Read>> {
    recomputed
        .iter()
        .find(|checked| {
            checked
                .path
                .as_deref()
                .and_then(Path::file_name)
                .is_some_and(|name| name == file)
        })
        .map(|checked| checked.why.clone())
}

/// A program whose `Caller.nvs` calls `open` through `mixed`, where a `[[restrict]]` entry
/// restricts the namespace `Secret`, `Secret.nvs` declares `Secret\Vault`, and `Extra.nvs` is
/// `extra`. The call's list of refused acts names every class of `Secret`.
fn restricted_tree(name: &str, extra: &str) -> (TempDir, Documents) {
    let dir = TempDir::new(nvs_repo::scratch(&format!("lsp-graph-restricted-{name}")));
    dir.write(
        "Blog/Caller.nvs",
        "<?nvs\nclass Caller\n{\n    public static function call(mixed $box): mixed\n    {\n        \
         return $box->open();\n    }\n}\n",
    );
    dir.write(
        "Blog/Secret.nvs",
        "<?nvs\nnamespace Secret;\n\nclass Vault\n{\n    public function open(): string\n    {\n        \
         return \"open\";\n    }\n}\n",
    );
    dir.write("Blog/Extra.nvs", extra);
    dir.write(
        "Blog/package.toml",
        "[[restrict]]\nuse = 'Secret'\nallow = ['Nowhere']\n",
    );
    dir.write(
        "Blog/main.nvs",
        "<?nvs\nrequire './Caller.nvs';\nrequire './Secret.nvs';\nrequire './Extra.nvs';\n\n\
         echo Caller::call(1), \"\\n\";\n",
    );
    let documents = Documents::new();
    request(&documents, &dir);
    (dir, documents)
}

/// A class another file adds to a restricted namespace moves the read of that namespace's
/// classes, so the file whose call lists the refused acts is checked again. A class outside the
/// namespace moves no read of it.
#[test]
fn a_class_another_file_adds_to_a_restricted_namespace_moves_the_read_of_its_classes() {
    let (dir, documents) = restricted_tree("namespace", NO_SUBCLASS);
    let recomputed = edit_below(
        &documents,
        &dir,
        "Extra.nvs",
        "<?nvs\nclass Another\n{\n}\n",
    );
    assert_eq!(why_of(&recomputed, "Caller.nvs"), None, "{recomputed:?}");
    let recomputed = edit_below(
        &documents,
        &dir,
        "Extra.nvs",
        "<?nvs\nnamespace Secret;\n\nclass Safe\n{\n    public function open(): string\n    {\n        \
         return \"open\";\n    }\n}\n",
    );
    assert_eq!(
        why_of(&recomputed, "Caller.nvs"),
        Some(Some(Read::Used("Secret::\\<".to_owned()))),
        "{recomputed:?}"
    );
}
