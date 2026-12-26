//! A file a program autoloads or requires is analysed through that program's
//! `autoload` map.
//!
//! `rule:ide/an-open-document-is-its-own-entry-point` makes the open document
//! the entry of its own walk, and `rule:programs/autoload` forbids an
//! autoloaded file an `autoload` of its own. Put together, a class file opened
//! in an editor has no map to resolve `use Framework\Kernel;` through, and
//! neither has a test file its program requires by hand. What these cases hold
//! is that each borrows the one its program declares: which program that is,
//! that the borrowed half never reports anything, and that an edit to the
//! declaring file, or a `require` written into a required one, reaches the
//! documents that borrow from it.
//!
//! The fixtures are on disk, on `tests/index.rs`'s terms: a root is a directory
//! and a survey walks one. The framework sits *outside* the workspace root on
//! purpose, because that is where a shared framework checkout is.

use std::path::PathBuf;

use lsp_types::Uri;
use nvs_diagnostics::PositionEncoding;
use nvs_lsp::{Analysed, CheckScope, Documents, analyse, uri_of};
use nvs_test::temp::TempDir;

/// A new scratch directory for the case `name`.
fn temp(name: &str) -> TempDir {
    TempDir::new(nvs_repo::scratch(&format!("lsp-autoload-{name}")))
}

/// A test's directory in the protocol's and the editor's terms.
trait Wire {
    fn uri(&self, name: &str) -> Uri;
    /// Opens `name` as a buffer holding `text`.
    fn open(&self, documents: &mut Documents, name: &str, text: &str);
}

impl Wire for TempDir {
    fn uri(&self, name: &str) -> Uri {
        uri_of(&self.at(name)).expect("a temp path is UTF-8")
    }

    fn open(&self, documents: &mut Documents, name: &str, text: &str) {
        documents.open(self.uri(name), 1, text.to_owned());
    }
}

/// The program's entry point: the only file that may declare `autoload`.
const BOOT: &str = "<?nvs\nautoload('../../Framework/src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\
                    autoload('../src', {prefix: 'Blog', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse Blog\\Index;\n\nnew Index();\n";

/// A class the program autoloads, naming a framework class it autoloads too.
const INDEX: &str = "<?nvs\nnamespace Blog;\n\nuse Framework\\Kernel;\n\nclass Index {\n    \
                     public function constructor() {\n        new Kernel();\n    }\n}\n";

/// The framework class, under a root outside the workspace.
const KERNEL: &str = "<?nvs\nnamespace Framework;\n\nclass Kernel {\n    \
                      public function constructor() {}\n}\n";

/// The test program's entry point: it requires each test file by hand and
/// then the bootstrap file, and declares nothing itself.
const TESTS: &str = "<?nvs\nrequire 'ApplicationTest.nvs';\nrequire '../public/index.nvs';\n";

/// A test file the program requires. It lies under no root, so nothing
/// autoloads it, and it names classes both roots hold.
const APPLICATION_TEST: &str = "<?nvs\nuse Blog\\Index;\nuse Framework\\Kernel;\n\n\
                                final class ApplicationTest {\n    \
                                public function run(): void {\n        new Index();\n        \
                                new Kernel();\n    }\n}\n";

/// The application as a developer has it on disk, and the workspace root an
/// editor would name for it.
fn application(name: &str) -> (TempDir, PathBuf) {
    let dir = temp(name);
    dir.write("app/public/index.nvs", BOOT);
    dir.write("app/src/Index.nvs", INDEX);
    dir.write("app/tests/index.nvs", TESTS);
    dir.write("app/tests/ApplicationTest.nvs", APPLICATION_TEST);
    dir.write("Framework/src/Kernel.nvs", KERNEL);
    let root = dir.at("app");
    (dir, root)
}

/// Every diagnostic code `analysed` reported, in report order.
fn codes(analysed: &Analysed) -> Vec<&'static str> {
    analysed
        .diags
        .iter()
        .filter_map(|diagnostic| diagnostic.code.map(|code| code.as_str()))
        .collect()
}

/// The names of the files `analysed` depends on, as `dir/file`.
fn tails(analysed: &Analysed) -> Vec<String> {
    analysed
        .files()
        .map(|path| {
            let mut parts: Vec<String> = path
                .components()
                .rev()
                .take(2)
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            parts.reverse();
            parts.join("/")
        })
        .collect()
}

/// The premise: with no survey behind it, the open class file is a program of
/// one file, and the name its real program resolves is unresolved.
#[test]
fn an_autoloaded_file_analysed_alone_cannot_resolve_its_imports() {
    let (dir, _root) = application("alone");
    let mut documents = Documents::new();
    dir.open(&mut documents, "app/src/Index.nvs", INDEX);

    let analysed = analyse(&documents, &dir.uri("app/src/Index.nvs")).expect("it is open");
    assert!(
        codes(&analysed).contains(&"E0306"),
        "the fixture no longer shows the gap the survey closes: {:?}",
        codes(&analysed),
    );
}

/// The case the rule was written for: the same document, after a survey of the
/// workspace, resolves the framework class through the program's map — and the
/// walk read the framework file to do it.
#[test]
fn an_autoloaded_file_borrows_the_map_of_the_program_that_autoloads_it() {
    let (dir, root) = application("borrows");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    dir.open(&mut documents, "app/src/Index.nvs", INDEX);

    let analysed = analyse(&documents, &dir.uri("app/src/Index.nvs")).expect("it is open");
    assert_eq!(codes(&analysed), Vec::<&str>::new());
    let read = tails(&analysed);
    assert!(read.contains(&"src/Kernel.nvs".to_owned()), "{read:?}");
    // The declaring file is a dependency without having been read by the walk.
    assert!(read.contains(&"public/index.nvs".to_owned()), "{read:?}");
}

/// What the borrowed map is for, from the cursor's side: a jump from the
/// `use` line of the class file lands in the framework file the map found.
#[test]
fn a_use_line_in_an_autoloaded_file_jumps_to_the_file_it_imports() {
    let (dir, root) = application("jump");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    dir.open(&mut documents, "app/src/Index.nvs", INDEX);

    let analysed = analyse(&documents, &dir.uri("app/src/Index.nvs")).expect("it is open");
    let on_kernel = INDEX.find("Kernel;").expect("the import is written") + 3;
    let offset = u32::try_from(on_kernel).expect("a test document is short");
    let declared = nvs_lsp::definition::at(
        &analysed,
        &nvs_lsp::completion_files::CompletionFiles::default(),
        offset,
        PositionEncoding::Utf8,
    )
    .expect("the import resolved through the borrowed map");
    assert!(
        declared.path.ends_with("Framework/src/Kernel.nvs"),
        "{}",
        declared.path.display(),
    );
    assert_eq!(
        (declared.range.start.line, declared.range.start.character),
        (3, 6)
    );
}

/// The entry point lends and never borrows: it is analysed exactly as
/// `nvs check` analyses it, survey or no survey.
#[test]
fn the_declaring_file_is_analysed_as_it_always_was() {
    let (dir, root) = application("declaring");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    dir.open(&mut documents, "app/public/index.nvs", BOOT);

    let analysed = analyse(&documents, &dir.uri("app/public/index.nvs")).expect("it is open");
    assert_eq!(codes(&analysed), Vec::<&str>::new());
    assert!(analysed.lent.is_empty());
}

/// Under `open` scope nothing under the root is read, so the map is lent only
/// once the declaring file is a document too.
#[test]
fn open_scope_lends_from_the_open_documents_alone() {
    let (dir, root) = application("open-scope");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Open, Some(&root));
    dir.open(&mut documents, "app/src/Index.nvs", INDEX);
    documents.resurvey(&dir.at("app/src/Index.nvs"));

    let uri = dir.uri("app/src/Index.nvs");
    let alone = analyse(&documents, &uri).expect("it is open");
    assert!(codes(&alone).contains(&"E0306"), "{:?}", codes(&alone));

    dir.open(&mut documents, "app/public/index.nvs", BOOT);
    documents.resurvey(&dir.at("app/public/index.nvs"));
    let lent = analyse(&documents, &uri).expect("it is open");
    assert_eq!(codes(&lent), Vec::<&str>::new());
}

/// An edit to the declaring file reaches the document that borrowed from it:
/// it is on the republish list, and its next analysis reads the edited map.
#[test]
fn editing_the_declaring_file_reaches_the_documents_that_borrowed_from_it() {
    let (dir, root) = application("edit");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    dir.open(&mut documents, "app/src/Index.nvs", INDEX);
    dir.open(&mut documents, "app/public/index.nvs", BOOT);

    let uri = dir.uri("app/src/Index.nvs");
    let before = analyse(&documents, &uri).expect("it is open");
    assert_eq!(codes(&before), Vec::<&str>::new());
    documents.record_graph(&uri, before.files());

    // The framework's declaration goes, in the buffer and not on disk.
    let edited = BOOT.replace("autoload('../../Framework/src', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n", "");
    let boot = dir.at("app/public/index.nvs");
    assert!(documents.change(&dir.uri("app/public/index.nvs"), 2, edited));
    documents.resurvey(&boot);

    assert!(documents.to_republish(&boot).contains(&&uri));
    let after = analyse(&documents, &uri).expect("it is open");
    assert!(codes(&after).contains(&"E0306"), "{:?}", codes(&after));
}

/// A program whose open class links to the route of a class in another file.
/// `Index::own` links to a method of its own file that has no route.
const LINKING_BOOT: &str = "<?nvs\nautoload('../src', {prefix: 'Blog', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse Blog\\Index;\n\nnew Index();\n";
const LINKING_INDEX: &str = "<?nvs\nnamespace Blog;\n\nclass Index {\n    \
                             public function link(): string {\n        \
                             return Core\\Router::url(Pages::show);\n    }\n\n    \
                             public function own(): string {\n        \
                             return Core\\Router::url(Index::link);\n    }\n}\n";
const LINKING_PAGES: &str = "<?nvs\nnamespace Blog;\n\nclass Pages {\n    \
                             #[Core\\Route(path: '/pages', method: Core\\Http\\Method::Get)]\n    \
                             #[Core\\Access(allow: Core\\Audience::Public)]\n    \
                             public function show(): string {\n        \
                             return 'pages';\n    }\n}\n";

/// The open document's analysis checks its own bodies alone, and a file whose
/// checked output is not current is left out of it, routes included. A link
/// to a route of such a file is not reported as a link to a method with no
/// route. A link to a method of the document itself still is.
#[test]
fn a_link_to_a_route_of_a_file_the_analysis_left_out_is_not_an_error() {
    let dir = temp("left-out-route");
    dir.write("app/public/index.nvs", LINKING_BOOT);
    dir.write("app/src/Index.nvs", LINKING_INDEX);
    dir.write("app/src/Pages.nvs", LINKING_PAGES);
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&dir.at("app")));
    dir.open(&mut documents, "app/src/Index.nvs", LINKING_INDEX);

    let analysed = analyse(&documents, &dir.uri("app/src/Index.nvs")).expect("it is open");
    assert!(
        tails(&analysed).contains(&"src/Pages.nvs".to_owned()),
        "the walk reached the file that declares the route: {:?}",
        tails(&analysed),
    );
    assert_eq!(codes(&analysed), ["E0754"]);
    let own = &analysed
        .diags
        .iter()
        .next()
        .expect("one diagnostic")
        .message;
    assert!(own.contains("Blog\\Index::link"), "{own}");
}

/// The open `Index`'s analysis of the linking program, with `index` and
/// `pages` as its class files and `more` as other files under `app/src/`.
/// `Pages.nvs` is left out of it.
fn analyse_linking(name: &str, index: &str, pages: &str, more: &[(&str, &str)]) -> Analysed {
    let dir = temp(name);
    dir.write("app/public/index.nvs", LINKING_BOOT);
    dir.write("app/src/Index.nvs", index);
    dir.write("app/src/Pages.nvs", pages);
    for (file, text) in more {
        dir.write(&format!("app/src/{file}"), text);
    }
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&dir.at("app")));
    dir.open(&mut documents, "app/src/Index.nvs", index);
    analyse(&documents, &dir.uri("app/src/Index.nvs")).expect("it is open")
}

/// `Index` with one method that returns `link`.
fn index_linking(link: &str) -> String {
    format!(
        "<?nvs\nnamespace Blog;\n\nclass Index {{\n    \
         public function link(): string {{\n        return {link};\n    }}\n}}\n"
    )
}

/// A key that names neither a capture nor a `#[Query]` parameter of a route in
/// a left-out file is reported, as `nvs check` reports it.
#[test]
fn a_link_to_a_route_of_a_left_out_file_is_checked_for_its_keys() {
    let index = index_linking("Core\\Router::url(Pages::show, ['nope' => 1])");
    let analysed = analyse_linking("left-out-key", &index, LINKING_PAGES, &[]);
    assert_eq!(codes(&analysed), ["E0759"]);
}

/// A link to a method of a left-out file that has no route is `E0754`, because
/// that file's rows are built from its declarations.
#[test]
fn a_link_to_a_left_out_method_with_no_route_is_an_error() {
    let pages = LINKING_PAGES.replace(
        "\n}\n",
        "\n\n    public function plain(): string {\n        return 'plain';\n    }\n}\n",
    );
    let index = index_linking("Core\\Router::url(Pages::plain)");
    let analysed = analyse_linking("left-out-no-route", &index, &pages, &[]);
    assert_eq!(codes(&analysed), ["E0754"]);
    let message = &analysed
        .diags
        .iter()
        .next()
        .expect("one diagnostic")
        .message;
    assert!(message.contains("Blog\\Pages::plain"), "{message}");
}

/// The rows of a left-out file are built without walking its bodies: the
/// analysis checks the open document's bodies alone.
#[test]
fn a_left_out_files_route_rows_walk_no_body() {
    let analysed = analyse_linking("left-out-no-body", LINKING_INDEX, LINKING_PAGES, &[]);
    assert!(
        tails(&analysed).contains(&"src/Pages.nvs".to_owned()),
        "{:?}",
        tails(&analysed),
    );
    assert_eq!(analysed.work.checked, 1);
}

/// A left-out handler whose helper reads the request body gets no warning in
/// the open document's analysis: its body is not walked, so its calls are not
/// known there.
#[test]
fn a_left_out_handler_gets_no_helper_read_warning() {
    let draft = "<?nvs\nnamespace Blog;\n\n#[Core\\Json\\Derive]\nclass Draft {\n    \
                 public tainted string $title;\n    \
                 public function constructor(tainted string $title = \"\") {\n        \
                 $this->title = $title;\n    }\n}\n";
    let pages = "<?nvs\nnamespace Blog;\n\nclass Pages {\n    \
                 #[Core\\Route(path: '/drafts', method: Core\\Http\\Method::Post)]\n    \
                 #[Core\\Access(allow: Core\\Audience::Public)]\n    \
                 public function create(): void {\n        $this->decode();\n    }\n\n    \
                 private function decode(): void {\n        \
                 var $draft = Core\\Request::jsonAs<Draft>();\n    }\n}\n";
    let index = index_linking("Core\\Router::url(Pages::create)");
    let analysed = analyse_linking("left-out-helper", &index, pages, &[("Draft.nvs", draft)]);
    assert_eq!(codes(&analysed), Vec::<&str>::new());
}

/// Two programs over one source tree, both naming its root: the first in
/// entry-path order lends, so the answer does not depend on which was found
/// first.
#[test]
fn the_first_program_in_path_order_is_the_one_that_lends() {
    let dir = temp("two-programs");
    let boot = |lib: &str| {
        format!(
            "<?nvs\nautoload('../src', {{prefix: 'App', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true}});\nautoload('../{lib}', {{prefix: 'Lib', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true}});\n"
        )
    };
    dir.write("app/a/boot.nvs", &boot("lib-a"));
    dir.write("app/b/boot.nvs", &boot("lib-b"));
    let thing = "<?nvs\nnamespace Lib;\n\nclass Thing {}\n";
    dir.write("app/lib-a/Thing.nvs", thing);
    dir.write("app/lib-b/Thing.nvs", thing);
    let page = "<?nvs\nnamespace App;\n\nuse Lib\\Thing;\n\nclass Page {\n    \
                public function make(): Thing {\n        return new Thing();\n    }\n}\n";
    dir.write("app/src/Page.nvs", page);

    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&dir.at("app")));
    dir.open(&mut documents, "app/src/Page.nvs", page);

    let analysed = analyse(&documents, &dir.uri("app/src/Page.nvs")).expect("it is open");
    assert_eq!(codes(&analysed), Vec::<&str>::new());
    let read = tails(&analysed);
    assert!(read.contains(&"lib-a/Thing.nvs".to_owned()), "{read:?}");
    assert!(!read.contains(&"lib-b/Thing.nvs".to_owned()), "{read:?}");
}

/// A program at the workspace root holds every plain file under it and sorts
/// first, but the program whose declaration names the class file's root owns
/// it, and that one lends.
#[test]
fn a_program_that_names_the_files_root_outranks_one_at_the_root() {
    let dir = temp("owner-first");
    dir.write(
        "app/app.nvs",
        "<?nvs\nautoload('./demo', {prefix: 'Demo', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\necho 1;\n",
    );
    dir.write("app/bootstrap.nvs", "<?nvs\nautoload('./src', {prefix: 'Lib', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n");
    dir.write(
        "app/src/Point.nvs",
        "<?nvs\nnamespace Lib;\n\nclass Point {}\n",
    );
    let grouped = "<?nvs\nnamespace Lib;\n\nclass GroupedPoint extends Point {\n    \
                   public function group(): Point {\n        return new Point();\n    }\n}\n";
    dir.write("app/src/GroupedPoint.nvs", grouped);

    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&dir.at("app")));
    dir.open(&mut documents, "app/src/GroupedPoint.nvs", grouped);

    let analysed = analyse(&documents, &dir.uri("app/src/GroupedPoint.nvs")).expect("it is open");
    assert_eq!(codes(&analysed), Vec::<&str>::new());
}

/// A file a program requires borrows the map that program's chain declares,
/// though no root claims it and the entry that requires it declares nothing:
/// the test file resolves both roots' classes, and the entry itself, a lender,
/// borrows from nobody.
#[test]
fn a_required_file_borrows_the_map_of_the_program_that_requires_it() {
    let (dir, root) = application("required");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    dir.open(
        &mut documents,
        "app/tests/ApplicationTest.nvs",
        APPLICATION_TEST,
    );
    dir.open(&mut documents, "app/tests/index.nvs", TESTS);

    let test = analyse(&documents, &dir.uri("app/tests/ApplicationTest.nvs")).expect("it is open");
    assert_eq!(codes(&test), Vec::<&str>::new());
    let read = tails(&test);
    assert!(read.contains(&"src/Kernel.nvs".to_owned()), "{read:?}");
    assert!(read.contains(&"src/Index.nvs".to_owned()), "{read:?}");
    assert!(read.contains(&"public/index.nvs".to_owned()), "{read:?}");

    let entry = analyse(&documents, &dir.uri("app/tests/index.nvs")).expect("it is open");
    assert_eq!(codes(&entry), Vec::<&str>::new());
    assert!(entry.lent.is_empty());
}

/// A `require` written into a required file reaches the file it names: the
/// lender's walk is repeated, and the new file borrows the map at its next
/// analysis.
#[test]
fn a_require_added_to_a_required_file_lends_the_map_onward() {
    let (dir, root) = application("require-added");
    let helper = "<?nvs\nuse Blog\\Index;\n\nfinal class Helper {\n    \
                  public function make(): Index {\n        return new Index();\n    }\n}\n";
    dir.write("app/helpers/Helper.nvs", helper);
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    dir.open(&mut documents, "app/helpers/Helper.nvs", helper);
    dir.open(
        &mut documents,
        "app/tests/ApplicationTest.nvs",
        APPLICATION_TEST,
    );

    let uri = dir.uri("app/helpers/Helper.nvs");
    let alone = analyse(&documents, &uri).expect("it is open");
    assert!(codes(&alone).contains(&"E0306"), "{:?}", codes(&alone));

    // The helper sits outside every lender's directory and every root, so
    // nothing lends to it until this `require` is written.
    let edited = format!(
        "<?nvs\nrequire '../helpers/Helper.nvs';\n{}",
        &APPLICATION_TEST[6..]
    );
    let test = dir.at("app/tests/ApplicationTest.nvs");
    assert!(documents.change(&dir.uri("app/tests/ApplicationTest.nvs"), 2, edited));
    documents.resurvey(&test);

    let lent = analyse(&documents, &uri).expect("it is open");
    assert_eq!(codes(&lent), Vec::<&str>::new());
}

/// A plain file under the directory of a lender's entry borrows its map,
/// though nothing requires it and no root claims it: it is what `nvs test`
/// runs when the directory is named, and the editor reads it the same way. A
/// file in that directory that writes `require` is in the folder's program
/// too, and borrows the same map.
#[test]
fn a_plain_file_under_a_lenders_directory_borrows_its_map() {
    let (dir, root) = application("plain");
    let plain = "<?nvs\nuse Blog\\Index;\n\nfinal class PlainTest {\n    \
                 public function run(): Index {\n        return new Index();\n    }\n}\n";
    dir.write("app/tests/unit/PlainTest.nvs", plain);
    let own = "<?nvs\nrequire '../src/Index.nvs';\nuse Framework\\Kernel;\n\nnew Kernel();\n";
    dir.write("app/tests/own.nvs", own);
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    dir.open(&mut documents, "app/tests/unit/PlainTest.nvs", plain);
    dir.open(&mut documents, "app/tests/own.nvs", own);

    let lent = analyse(&documents, &dir.uri("app/tests/unit/PlainTest.nvs")).expect("it is open");
    assert_eq!(codes(&lent), Vec::<&str>::new());
    let read = tails(&lent);
    assert!(read.contains(&"public/index.nvs".to_owned()), "{read:?}");

    let requiring = analyse(&documents, &dir.uri("app/tests/own.nvs")).expect("it is open");
    assert_eq!(codes(&requiring), Vec::<&str>::new());
    assert!(!requiring.lent.is_empty());
}

/// A plain test file sees a class another plain file of its test folder
/// declares, as `nvs test` of the folder compiles them together. An edit that
/// removes the class reaches the file that used it, and a name nothing
/// declares is still reported.
#[test]
fn a_plain_test_file_resolves_a_sibling_class() {
    let dir = temp("sibling");
    let test = "<?nvs\nfinal class CartTest {\n    \
                public function run(): Helper {\n        return new Helper();\n    }\n}\n";
    let helper = "<?nvs\nfinal class Helper {\n    public function constructor() {}\n}\n";
    let missing = "<?nvs\nfinal class OtherTest {\n    \
                   public function run(): Missing {\n        return new Missing();\n    }\n}\n";
    dir.write("app/nvs.toml", "");
    dir.write("app/tests/unit/CartTest.nvs", test);
    dir.write("app/tests/support/Helper.nvs", helper);
    dir.write("app/tests/OtherTest.nvs", missing);
    let root = dir.at("app");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    dir.open(&mut documents, "app/tests/unit/CartTest.nvs", test);
    dir.open(&mut documents, "app/tests/OtherTest.nvs", missing);

    let uri = dir.uri("app/tests/unit/CartTest.nvs");
    let before = analyse(&documents, &uri).expect("it is open");
    assert_eq!(codes(&before), Vec::<&str>::new());
    assert!(tails(&before).contains(&"support/Helper.nvs".to_owned()));
    documents.record_graph(&uri, before.files());

    let other = analyse(&documents, &dir.uri("app/tests/OtherTest.nvs")).expect("it is open");
    assert!(codes(&other).contains(&"E0303"), "{:?}", codes(&other));

    // The helper's class goes, in a buffer and not on disk.
    let path = dir.at("app/tests/support/Helper.nvs");
    dir.open(&mut documents, "app/tests/support/Helper.nvs", "<?nvs\n");
    documents.resurvey(&path);
    assert!(documents.to_republish(&path).contains(&&uri));
    let after = analyse(&documents, &uri).expect("it is open");
    assert!(codes(&after).contains(&"E0303"), "{:?}", codes(&after));
}

/// The survey skips a folder `.gitignore` names, and with it the program in
/// that folder. Opening a class file there searches the folder it is in, so
/// the program is found and lends its map.
#[test]
fn a_file_in_an_ignored_folder_borrows_the_map_of_the_program_beside_it() {
    let dir = temp("ignored");
    dir.write("site/.gitignore", "/addons/\n");
    dir.write(
        "site/addons/Shop/public/index.nvs",
        "<?nvs\nautoload('../src', {prefix: 'Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse Shop\\Cart;\n\nnew Cart();\n",
    );
    let cart = "<?nvs\nnamespace Shop;\n\nclass Cart {\n    \
                public function total(): int {\n        return (new Price())->cents();\n    }\n}\n";
    dir.write("site/addons/Shop/src/Cart.nvs", cart);
    dir.write(
        "site/addons/Shop/src/Price.nvs",
        "<?nvs\nnamespace Shop;\n\nclass Price {\n    \
         public function cents(): int {\n        return 100;\n    }\n}\n",
    );
    let root = dir.at("site");
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    dir.open(&mut documents, "site/addons/Shop/src/Cart.nvs", cart);

    let analysed =
        analyse(&documents, &dir.uri("site/addons/Shop/src/Cart.nvs")).expect("it is open");
    assert_eq!(codes(&analysed), Vec::<&str>::new());
    let read = tails(&analysed);
    assert!(read.contains(&"public/index.nvs".to_owned()), "{read:?}");
}

/// A cursor on a prefix's `{..}` segment is told which directory name the
/// segment is replaced by, and the namespace below it is spelled with that
/// name. A `.lspt` case cannot hold this: its document sits at the top of a
/// scratch directory whose own name is not a namespace segment.
#[test]
fn a_braced_prefix_segment_hovers_as_the_directory_name_it_reaches() {
    let dir = temp("braced");
    let boot = "<?nvs\nautoload('src', {prefix: 'App\\{..}', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n";
    dir.write("Blog/public/index.nvs", boot);
    dir.write(
        "Blog/public/src/Post.nvs",
        "<?nvs\nnamespace App\\Blog;\nclass Post { }\n",
    );
    let mut documents = Documents::new();
    dir.open(&mut documents, "Blog/public/index.nvs", boot);

    let analysed = analyse(&documents, &dir.uri("Blog/public/index.nvs")).expect("it is open");
    let on_braces = boot.find("{..}").expect("the segment is written") + 1;
    let offset = u32::try_from(on_braces).expect("a test document is short");
    let hover = nvs_lsp::hover::at(
        &analysed,
        &nvs_lsp::completion_files::CompletionFiles::default(),
        offset,
        PositionEncoding::Utf8,
    )
    .expect("the prefix hovers");
    let lsp_types::HoverContents::Markup(markup) = hover.contents else {
        panic!("a hover is Markdown");
    };
    assert_eq!(
        markup.value,
        "`{..}` is `Blog`, the name of the directory it reaches.\n\n```nvs\nnamespace \
         App\\Blog\n```\n\nA name in this namespace is looked for in these directories, in \
         this order:\n\n- `src`",
    );
}

/// `nvs/fileKinds` lists every file that declares one type and nothing else,
/// with that type's kind, and every file with a route handler, with its routes
/// (`rule:ide/a-file-shows-what-it-declares`).
///
/// The five kinds each have a file under the autoload root. The framework
/// class outside the workspace is in the list because the program reaches it.
/// The test file is reached by `require` and declares one class, so it is in
/// the list too. The two entry points declare nothing, and the script with a
/// class and a statement has a second thing in it, so none of the three is.
/// The class with two routes is listed with its kind and both routes, in
/// source order. The script with a routed class and a statement has no kind,
/// and is listed for its route alone.
#[test]
fn a_file_that_declares_one_type_is_listed_with_its_kind() {
    let (dir, root) = application("file-kinds");
    dir.write(
        "app/src/Page.nvs",
        "<?nvs\nnamespace Blog;\n\ninterface Page { }\n",
    );
    dir.write(
        "app/src/Status.nvs",
        "<?nvs\nnamespace Blog;\n\nenum Status {\n    Draft = 1,\n    Live = 2,\n}\n",
    );
    dir.write(
        "app/src/Post.nvs",
        "<?nvs\nnamespace Blog;\n\ntype Post = {title: string};\n",
    );
    dir.write(
        "app/src/Cached.nvs",
        "<?nvs\nnamespace Blog;\n\nattribute Cached on method { seconds: int }\n",
    );
    dir.write("app/bin/tool.nvs", "<?nvs\nclass Tool { }\necho 1;\n");
    dir.write(
        "app/src/Posts.nvs",
        "<?nvs\nnamespace Blog;\n\nuse Core\\Access;\nuse Core\\Audience;\nuse \
         Core\\Http\\Method;\nuse Core\\Route;\n\nfinal class Posts {\n    \
         #[Route(path: '/posts', method: Method::Get)]\n    \
         #[Access(allow: Audience::Public)]\n    \
         public static function list(): void {}\n\n    \
         #[Route(path: '/posts/{id}', method: Method::Post)]\n    \
         #[Access(allow: Audience::Public)]\n    \
         public static function save(tainted string $id): void {}\n}\n",
    );
    dir.write(
        "app/bin/serve.nvs",
        "<?nvs\nuse Core\\Access;\nuse Core\\Audience;\nuse Core\\Http\\Method;\nuse \
         Core\\Route;\n\nfinal class Home {\n    \
         #[Route(path: '/', method: Method::Get)]\n    \
         #[Access(allow: Audience::Public)]\n    \
         public static function show(): void {}\n}\n\necho 1;\n",
    );
    let mut documents = Documents::new();
    documents.survey(CheckScope::Workspace, Some(&root));
    let index = nvs_lsp::SymbolIndex::build(&documents, CheckScope::Workspace, Some(&root));

    let mut listed: Vec<(String, Option<&str>, Vec<String>)> = nvs_lsp::file_kinds::answer(&index)
        .into_iter()
        .map(|file| {
            let name = file.uri.rsplit('/').next().unwrap_or_default().to_owned();
            (name, file.kind, file.routes)
        })
        .collect();
    listed.sort_unstable();
    let plain = |name: &str, kind: &'static str| (name.to_owned(), Some(kind), Vec::new());
    assert_eq!(
        listed,
        vec![
            plain("ApplicationTest.nvs", "class"),
            plain("Cached.nvs", "attribute"),
            plain("Index.nvs", "class"),
            plain("Kernel.nvs", "class"),
            plain("Page.nvs", "interface"),
            plain("Post.nvs", "type"),
            (
                "Posts.nvs".to_owned(),
                Some("class"),
                vec!["GET /posts".to_owned(), "POST /posts/{id}".to_owned()],
            ),
            plain("Status.nvs", "enum"),
            ("serve.nvs".to_owned(), None, vec!["GET /".to_owned()]),
        ],
    );
}
