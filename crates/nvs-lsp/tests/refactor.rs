//! The check every refactoring's edit passes before it is written
//! (`rule:ide/a-refactoring-checks-its-edit-before-it-writes`).
//!
//! `nvs_lsp::refactor::checked` applies rewrites in memory and analyses each
//! entry the index filed a checked file under, once, after the edit, against
//! the errors the index recorded before it. These tests hold it to its three answers: an
//! added error refuses the edit and names that error, an edit that adds none
//! comes back unchanged, and a warning never refuses it. The others count the
//! entries it analysed and the files it parsed and checked.
//!
//! The project is on disk, because a workspace is a directory walked for
//! `.nvs` files and an autoload root is a directory too.

use std::fs;
use std::path::PathBuf;

use nvs_diagnostics::canonical_key;
use nvs_lsp::refactor::{self, Broken};
use nvs_lsp::rename::Rewrite;
use nvs_lsp::{Site, Workspace, workspace};

/// The program's entry point: it autoloads `Shop` and calls `Cart::addItem`
/// on line 6.
const INDEX: &str = "<?nvs\nautoload('../src', {prefix: 'Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse Shop\\Cart;\n\n\
                     var $total = (new Cart())->addItem(3);\necho $total;\n";

/// The class the edits change.
const CART: &str = "<?nvs\nnamespace Shop;\n\nclass Cart {\n    public int $total = 0;\n\n    \
                    public function addItem(int $n): int {\n        \
                    $this->total = $this->total + $n;\n        return $this->total;\n    }\n}\n";

/// A class of the same namespace that does not read `Cart`.
const WISHLIST: &str = "<?nvs\nnamespace Shop;\n\nclass Wishlist {\n    \
                        public function count(): int {\n        return 0;\n    }\n}\n";

/// A second program that reads nothing of `Shop`.
const OTHER: &str = "<?nvs\necho 'other';\n";

/// The `Shop` project in a scratch directory, deleted when it is dropped, and
/// the workspace built over it.
struct Project {
    dir: nvs_repo::Scratch,
    workspace: Workspace,
}

impl Project {
    fn new(name: &str) -> Self {
        let dir = nvs_repo::scratch(&format!("lsp-refactor-{name}"));
        for (path, text) in [
            ("public/index.nvs", INDEX),
            ("src/Cart.nvs", CART),
            ("src/Wishlist.nvs", WISHLIST),
            ("other/main.nvs", OTHER),
        ] {
            let at = dir.join(path);
            fs::create_dir_all(at.parent().expect("a file has a directory"))
                .expect("a writable scratch directory");
            fs::write(at, text).expect("a writable scratch file");
        }
        let workspace = workspace(&dir);
        Self { dir, workspace }
    }

    fn key(&self, path: &str) -> PathBuf {
        canonical_key(&self.dir.join(path))
    }

    /// A rewrite of the first `old` in the file at `path` to `new`.
    fn rewrite(&self, path: &str, text: &str, old: &str, new: &str) -> Rewrite {
        let start = text.find(old).expect("the text has the old part");
        let pos = |at: usize| u32::try_from(at).expect("a small file");
        Rewrite {
            site: Site {
                path: self.key(path).into(),
                start: pos(start),
                end: pos(start + old.len()),
            },
            text: new.to_owned(),
        }
    }

    fn checked(&self, rewrites: Vec<Rewrite>) -> Result<refactor::Checked, Broken> {
        refactor::checked(
            self.workspace.documents(),
            self.workspace.index(),
            rewrites,
            &[],
        )
    }
}

#[test]
fn an_edit_that_adds_an_error_is_refused_and_names_the_error() {
    let project = Project::new("adds-an-error");
    let rewrite = project.rewrite("src/Cart.nvs", CART, "addItem", "addItems");

    let broken = project
        .checked(vec![rewrite])
        .expect_err("the call in index.nvs no longer finds its method");

    assert_eq!(*broken.site.path, *project.key("public/index.nvs"));
    assert_eq!(broken.code.as_deref(), Some("E0405"), "{broken:?}");
    assert_eq!(broken.line, 6, "{broken:?}");
    let refusal = broken.refusal();
    assert!(
        refusal.contains("index.nvs:6:") && refusal.contains("E0405"),
        "{refusal}"
    );
}

#[test]
fn an_edit_that_adds_no_error_is_returned_unchanged() {
    let project = Project::new("adds-no-error");
    let rewrites = vec![
        project.rewrite("src/Cart.nvs", CART, "addItem", "addItems"),
        project.rewrite("public/index.nvs", INDEX, "addItem", "addItems"),
    ];

    let checked = project
        .checked(rewrites.clone())
        .expect("both sites are renamed together");

    assert_eq!(checked.rewrites, rewrites);
    assert!(
        checked.analysed.contains(&project.key("public/index.nvs")),
        "{:?}",
        checked.analysed
    );
}

#[test]
fn a_warning_the_edit_adds_does_not_refuse_it() {
    let project = Project::new("adds-a-warning");
    // A `use` line nothing reads is the warning W1026.
    let rewrite = project.rewrite(
        "public/index.nvs",
        INDEX,
        "use Shop\\Cart;\n",
        "use Shop\\Cart;\nuse Shop\\Wishlist;\n",
    );

    let checked = project
        .checked(vec![rewrite.clone()])
        .expect("an unused import is a warning");

    assert_eq!(checked.rewrites, vec![rewrite]);
}

/// An edit to `Cart.nvs` analyses the one program the index filed it under,
/// once, and neither the file itself as an entry nor a program that does not
/// read it.
#[test]
fn the_check_analyses_each_entry_the_index_filed_a_checked_file_under() {
    let project = Project::new("entries-only");
    let rewrite = project.rewrite(
        "src/Cart.nvs",
        CART,
        "return $this->total;",
        "return $this->total + 0;",
    );

    let checked = project
        .checked(vec![rewrite])
        .expect("the edit adds no error");

    assert_eq!(
        checked.analysed,
        vec![project.key("public/index.nvs")],
        "the program that indexed Cart.nvs, once"
    );

    let nothing = project.checked(Vec::new()).expect("an empty edit");
    assert!(nothing.analysed.is_empty(), "{:?}", nothing.analysed);
}

/// The files a rename of `Cart::addItem` loads in a project whose bootstrap
/// autoloads `src/`, with `jobs` scripts under `jobs/` that each require the
/// bootstrap and read `Cart`, and the entries it analysed.
fn rename_with_jobs(jobs: usize) -> (u64, usize) {
    let dir = nvs_repo::scratch(&format!("lsp-refactor-jobs-{jobs}"));
    let bootstrap = "<?nvs\nautoload('../src', {prefix: 'Shop', code: true});\n";
    let checkout = "<?nvs\nnamespace Shop;\n\nclass Checkout {\n    \
                    public function run(): int {\n        \
                    return (new Cart())->addItem(1);\n    }\n}\n";
    let job = "<?nvs\nrequire '../app/bootstrap.nvs';\nuse Shop\\Cart;\n\n\
               var $cart = new Cart();\necho $cart->total;\n";
    let mut files = vec![
        ("app/bootstrap.nvs".to_owned(), bootstrap.to_owned()),
        ("src/Cart.nvs".to_owned(), CART.to_owned()),
        ("src/Checkout.nvs".to_owned(), checkout.to_owned()),
        ("src/Wishlist.nvs".to_owned(), WISHLIST.to_owned()),
    ];
    for n in 0..jobs {
        files.push((format!("jobs/job{n}.nvs"), job.to_owned()));
    }
    for (path, text) in &files {
        let at = dir.join(path);
        fs::create_dir_all(at.parent().expect("a file has a directory"))
            .expect("a writable scratch directory");
        fs::write(at, text).expect("a writable scratch file");
    }
    let project = Project {
        workspace: workspace(&dir),
        dir,
    };
    let rewrites = vec![
        project.rewrite("src/Cart.nvs", CART, "addItem", "addItems"),
        project.rewrite("src/Checkout.nvs", checkout, "addItem", "addItems"),
    ];
    let before = project.workspace.index().work();
    let checked = project.checked(rewrites).expect("both sites are renamed");
    let after = project.workspace.index().work();
    (
        after.files.loaded - before.files.loaded,
        checked.analysed.len(),
    )
}

/// Two scripts or twenty that read `Cart` leave the rename's check with the
/// same files loaded and the same entries analysed: it walks each entry the
/// index filed a changed file under, never each reader.
#[test]
fn many_entries_that_read_a_renamed_method_add_no_walk() {
    let few = rename_with_jobs(2);
    let many = rename_with_jobs(20);
    assert_eq!(few, many, "(files loaded, entries analysed)");
    assert_eq!(
        few.1, 2,
        "the first job, which indexed Cart.nvs, and Checkout.nvs, which no script reads: {few:?}"
    );
}

/// The files `checked` parsed and checked, read as the growth of the
/// workspace index's work across the call.
fn work_of(project: &Project, rewrites: Vec<Rewrite>) -> (usize, usize) {
    let before = project.workspace.index().work();
    project.checked(rewrites).expect("the edit adds no error");
    let after = project.workspace.index().work();
    (after.parsed - before.parsed, after.checked - before.checked)
}

/// A rename of `Cart::addItem` writes `Cart.nvs` and `index.nvs`. Its check
/// parses each of them once and checks each of them once. The state before
/// the edit is the settled index's, so it costs nothing, and no other file
/// reads the method.
#[test]
fn a_rename_parses_each_file_once_and_checks_only_the_files_its_edit_reaches() {
    let project = Project::new("rename-counted");
    let rewrites = vec![
        project.rewrite("src/Cart.nvs", CART, "addItem", "addItems"),
        project.rewrite("public/index.nvs", INDEX, "addItem", "addItems"),
    ];
    assert_eq!(
        work_of(&project, rewrites),
        (2, 2),
        "the two rewritten files, each parsed and checked once"
    );
}

/// Two renames checked as one list: `Cart::addItem` in two files and
/// `Wishlist::count`, which nothing calls. Every rewrite is applied before
/// one check, so each of the three files is parsed and checked once.
#[test]
fn a_list_of_renames_checks_each_reached_file_once() {
    let project = Project::new("renames-counted");
    let rewrites = vec![
        project.rewrite("src/Cart.nvs", CART, "addItem", "addItems"),
        project.rewrite("public/index.nvs", INDEX, "addItem", "addItems"),
        project.rewrite("src/Wishlist.nvs", WISHLIST, "count", "size"),
    ];
    assert_eq!(
        work_of(&project, rewrites),
        (3, 3),
        "the three rewritten files, each parsed and checked once"
    );
}

/// Sets the modification time of every file under `dir` an hour back, so a
/// later index file is newer than each of them and their stamps are trusted.
fn age(dir: &std::path::Path) {
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in fs::read_dir(&at).expect("a scratch directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                fs::File::options()
                    .write(true)
                    .open(&path)
                    .and_then(|file| file.set_modified(past))
                    .expect("a scratch file takes a modification time");
            }
        }
    }
}

/// Sets the modification time of the file at `path` to `ago` before now.
fn modified_ago(path: &std::path::Path, ago: std::time::Duration) {
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(std::time::SystemTime::now() - ago))
        .expect("a scratch file takes a modification time");
}

/// A second workspace, after one file's time moved with the same text and one
/// file's body changed, parses and checks the changed file alone. The load
/// reads the two files whose time moved, and the changed file's analysis
/// reads it once more. The file whose text is the same is not parsed.
#[test]
fn a_query_parses_only_the_files_whose_stamp_or_digest_moved() {
    let project = Project::new("query-moved");
    age(&project.dir);
    let file = project.dir.join("index/root.idx");
    drop(nvs_lsp::workspace_from(&project.dir, Some(&file)));
    assert!(file.is_file(), "the first workspace wrote its index file");

    let half_an_hour = std::time::Duration::from_secs(1800);
    modified_ago(&project.dir.join("src/Cart.nvs"), half_an_hour);
    let wishlist = project.dir.join("src/Wishlist.nvs");
    fs::write(&wishlist, WISHLIST.replace("return 0;", "return 1;"))
        .expect("a writable scratch file");
    modified_ago(&wishlist, half_an_hour);

    let again = nvs_lsp::workspace_from(&project.dir, Some(&file));
    let work = again.index().work();
    assert_eq!(
        (work.parsed, work.checked),
        (1, 1),
        "only Wishlist.nvs changed its text: {work:?}"
    );
    assert_eq!(
        work.files.read, 3,
        "two files read by the load, and Wishlist.nvs by its analysis: {work:?}"
    );
}

/// A second workspace over an unchanged tree, with the index file the first
/// one wrote, parses nothing and checks nothing.
#[test]
fn a_query_on_an_unchanged_tree_with_an_index_file_checks_nothing() {
    let project = Project::new("query-unchanged");
    age(&project.dir);
    let file = project.dir.join("index/root.idx");
    drop(nvs_lsp::workspace_from(&project.dir, Some(&file)));
    assert!(file.is_file(), "the first workspace wrote its index file");

    let again = nvs_lsp::workspace_from(&project.dir, Some(&file));
    let work = again.index().work();
    assert_eq!(
        (work.parsed, work.checked),
        (0, 0),
        "a query on an unchanged tree did work: {work:?}"
    );
}
