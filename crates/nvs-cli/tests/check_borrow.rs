//! `nvs check` on a file a program autoloads checks it through that program's
//! `autoload` map (`rule:ide/an-autoloaded-file-borrows-its-programs-map`).
//!
//! A class file under an `autoload` root may not declare `autoload` itself, so
//! checked as its own entry point every name its program autoloads would be
//! undeclared. These cases hold that the command finds the program that lends
//! the map, also for a name only the type phase reports, that a real mistake in the class file is still reported, that the
//! first program in path order lends, that a program naming the file's root
//! outranks one that only holds it by directory, that the nearest of those that
//! hold it by directory lends, that a file no program lends
//! to is checked as before, and that a file declaring its own map never
//! borrows. A check from below the program names the folder it searched and
//! `--root` finds the program, and a test file whose comment says `require`
//! still borrows its bootstrap's map. With `--count` they hold that the search
//! walks each program once and reads a shared library once, and that it
//! searches only the class file's own project.
//!
//! Through the built binary, because the survey's root is the working
//! directory the command runs in.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A project directory of the case's own under the target's scratch, removed
/// when the case ends.
struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(case: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("check-borrow")
            .join(case);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.dir.join(name);
        fs::create_dir_all(path.parent().expect("a fixture sits in a directory"))
            .expect("a scratch directory");
        fs::write(path, text).expect("a writable scratch file");
    }

    /// Runs `nvs check` with `args` from the project directory.
    fn check(&self, args: &[&str]) -> Output {
        self.check_in("", args)
    }

    /// Runs `nvs check` with `args` from `sub`, a directory under the project.
    fn check_in(&self, sub: &str, args: &[&str]) -> Output {
        let data = nvs_repo::scratch_private("nvsdata");
        Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(&*data)
            .arg("check")
            .args(args)
            .current_dir(self.dir.join(sub))
            .output()
            .expect("the `nvs` binary this test was built beside runs")
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The program: it maps `App` to `site/app` and uses one class from it.
const MAIN: &str = "<?nvs\nautoload('./app', {prefix: 'App', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse App\\User;\n\nnew User();\n";

/// A class the program autoloads, naming another one it autoloads.
const USER: &str = "<?nvs\nnamespace App;\n\nuse App\\Mailer;\n\nclass User {\n    \
                    public function send(): int {\n        return Mailer::count();\n    }\n}\n";

const MAILER: &str = "<?nvs\nnamespace App;\n\nclass Mailer {\n    \
                      public static function count(): int {\n        return 1;\n    }\n}\n";

/// `site/` holds the program and the classes it autoloads.
fn site(project: &Project) {
    project.write("site/main.nvs", MAIN);
    project.write("site/app/User.nvs", USER);
    project.write("site/app/Mailer.nvs", MAILER);
}

/// A class file checks clean through the map of the program that autoloads
/// it, in both renderings, exactly as the program does.
// covers: tools:cli/nvs-check
#[test]
fn a_class_file_checks_through_the_map_of_the_program_that_autoloads_it() {
    let project = Project::new("lent");
    site(&project);

    let program = project.check(&["site/main.nvs"]);
    assert_eq!(program.status.code(), Some(0), "{}", stderr(&program));

    let class = project.check(&["site/app/User.nvs"]);
    assert_eq!(class.status.code(), Some(0), "{}", stderr(&class));
    assert_eq!(String::from_utf8_lossy(&class.stdout), "no errors\n");

    let json = project.check(&["--json", "site/app/User.nvs"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    let document: serde_json::Value =
        serde_json::from_slice(&json.stdout).expect("`--json` writes one document");
    assert_eq!(document["diagnostics"], serde_json::json!([]));
}

/// A class file names a class of its own namespace without a `use`, only in a
/// type, in `new` and in `::class`. Name resolution reports nothing there, so
/// the undeclared name comes from the type phase, and it still starts the
/// search.
#[test]
fn a_name_only_the_type_phase_reports_still_finds_the_lender() {
    let project = Project::new("type-phase");
    site(&project);
    project.write(
        "site/app/Outbox.nvs",
        "<?nvs\nnamespace App;\n\nclass Outbox {\n    \
         public function mailer(Mailer $mailer): Mailer {\n        return $mailer;\n    }\n\n    \
         public function fresh(): Mailer {\n        return new Mailer();\n    }\n\n    \
         public function name(): string {\n        return Mailer::class;\n    }\n}\n",
    );

    let checked = project.check(&["site/app/Outbox.nvs"]);
    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
}

/// A mistake in the class file is reported, and the names the program
/// autoloads are not.
#[test]
fn a_mistake_in_a_lent_class_file_is_still_reported() {
    let project = Project::new("mistake");
    site(&project);
    project.write(
        "site/app/Broken.nvs",
        "<?nvs\nnamespace App;\n\nuse App\\Mailer;\n\nclass Broken {\n    \
         public function send(): int {\n        string $n = Mailer::count();\n        \
         return 0;\n    }\n}\n",
    );

    let output = project.check(&["site/app/Broken.nvs"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("error[E0401]"), "{stderr}");
    assert!(
        !stderr.contains("E0303") && !stderr.contains("E0306"),
        "{stderr}"
    );
}

/// A mistake in a class file the program autoloads names that file as a drive
/// path, without the `\\?\` a canonical Windows path carries. The class file
/// checked through its lender names it the same way.
#[cfg(windows)]
#[test]
fn a_diagnostic_in_an_autoloaded_file_names_it_without_the_verbatim_prefix() {
    let project = Project::new("verbatim");
    project.write(
        "site/main.nvs",
        "<?nvs\nautoload('./app', {prefix: 'App', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse App\\Broken;\n\nnew Broken();\n",
    );
    project.write(
        "site/app/Broken.nvs",
        "<?nvs\nnamespace App;\n\nclass Broken {\n    \
         public function send(): int {\n        string $n = 1;\n        \
         return 0;\n    }\n}\n",
    );

    for entry in ["site/main.nvs", "site/app/Broken.nvs"] {
        let output = project.check(&[entry]);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains("Broken.nvs"), "{stderr}");
        assert!(!stderr.contains(r"\\?\"), "{stderr}");
    }
}

/// A file no program lends to reports its undeclared names as before.
#[test]
fn a_file_no_program_lends_to_is_checked_as_before() {
    let project = Project::new("unlent");
    site(&project);
    project.write(
        "other/Lone.nvs",
        "<?nvs\nnamespace Other;\n\nuse App\\User;\n\nclass Lone {\n    \
         public function make(): User {\n        return new User();\n    }\n}\n",
    );

    let output = project.check(&["other/Lone.nvs"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("E0306") || stderr.contains("E0303"),
        "{stderr}"
    );
}

/// Two programs map one source tree and give `Lib` different roots. The
/// first by entry path lends, and its map alone.
#[test]
fn the_first_program_by_entry_path_lends() {
    let project = Project::new("two-lenders");
    project.write(
        "one.nvs",
        "<?nvs\nautoload('./shared', {prefix: 'App', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\nautoload('./lib_one', {prefix: 'Lib', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
    );
    project.write(
        "two.nvs",
        "<?nvs\nautoload('./shared', {prefix: 'App', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\nautoload('./lib_two', {prefix: 'Lib', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
    );
    project.write(
        "lib_one/Thing.nvs",
        "<?nvs\nnamespace Lib;\n\nclass Thing {\n    \
         public static function one(): int {\n        return 1;\n    }\n}\n",
    );
    project.write(
        "lib_two/Thing.nvs",
        "<?nvs\nnamespace Lib;\n\nclass Thing {\n    \
         public static function two(): int {\n        return 2;\n    }\n}\n",
    );
    project.write(
        "shared/One.nvs",
        "<?nvs\nnamespace App;\n\nuse Lib\\Thing;\n\nclass One {\n    \
         public function get(): int {\n        return Thing::one();\n    }\n}\n",
    );
    project.write(
        "shared/Two.nvs",
        "<?nvs\nnamespace App;\n\nuse Lib\\Thing;\n\nclass Two {\n    \
         public function get(): int {\n        return Thing::two();\n    }\n}\n",
    );

    let one = project.check(&["shared/One.nvs"]);
    assert_eq!(one.status.code(), Some(0), "{}", stderr(&one));
    let two = project.check(&["shared/Two.nvs"]);
    let stderr = stderr(&two);
    assert_eq!(
        two.status.code(),
        Some(1),
        "`one.nvs` lends, and its `Thing` has no `two`: {stderr}"
    );
    assert!(
        !stderr.contains("E0303") && !stderr.contains("E0306"),
        "{stderr}"
    );
}

/// A program at the project's root holds every plain file in the tree by the
/// directory test, and here it sorts first. The program whose declaration
/// names the class file's root owns the file, so its map lends.
#[test]
fn a_program_that_names_the_files_root_outranks_one_at_the_root() {
    let project = Project::new("owner-first");
    project.write(
        "app.nvs",
        "<?nvs\nautoload('./demo', {prefix: 'Demo', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\necho 1;\n",
    );
    project.write("bootstrap.nvs", "<?nvs\nautoload('./src', {prefix: 'Lib', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n");
    project.write(
        "src/Point.nvs",
        "<?nvs\nnamespace Lib;\n\nclass Point {\n    \
         public function value(): int {\n        return 1;\n    }\n}\n",
    );
    project.write(
        "src/GroupedPoint.nvs",
        "<?nvs\nnamespace Lib;\n\nclass GroupedPoint extends Point {\n    \
         public function group(): Point {\n        return new Point();\n    }\n}\n",
    );

    let checked = project.check(&["src/GroupedPoint.nvs"]);
    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
}

/// A test directory's bootstrap requires the project's map and a second one.
/// A program at the root sorts first and holds the test file by the directory
/// test too, but the bootstrap's directory is nearer, so its map lends, and the
/// class only the second map reaches resolves.
#[test]
fn the_nearest_program_that_holds_a_test_file_lends() {
    let project = Project::new("nearest-holder");
    project.write("autoload.nvs", "<?nvs\nautoload('./src', {prefix: 'Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n");
    project.write(
        "examples/autoload.nvs",
        "<?nvs\nautoload('./src', {prefix: 'Shop\\Examples', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
    );
    project.write(
        "examples/src/Example.nvs",
        "<?nvs\nnamespace Shop\\Examples;\n\ninterface Example {\n    \
         public function title(): string;\n}\n",
    );
    project.write(
        "tests/bootstrap.nvs",
        "<?nvs\nrequire '../autoload.nvs';\nrequire '../examples/autoload.nvs';\n",
    );
    project.write(
        "tests/ExampleTest.nvs",
        "<?nvs\nuse Shop\\Examples\\Example;\n\nfinal class ExampleTest {\n    \
         public function titleOf(Example $example): string {\n        \
         return $example->title();\n    }\n}\n",
    );

    let checked = project.check(&["tests/ExampleTest.nvs"]);
    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
}

/// A class file checked from its own directory finds no program there. The
/// first unresolved name carries a note naming the folder searched and
/// `--root`, and with `--root` naming the program's folder the file is clean.
// covers: tools:cli/nvs-check
#[test]
fn a_check_from_below_the_program_names_the_folder_it_searched_and_root_finds_it() {
    let project = Project::new("root");
    site(&project);

    let output = project.check_in("site/app", &["User.nvs"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert_eq!(stderr.matches("nvs check --root").count(), 1, "{stderr}");
    assert!(stderr.contains("no program in `"), "{stderr}");
    assert!(
        stderr.contains("app` gives this file an `autoload` map"),
        "{stderr}"
    );

    let rooted = project.check_in("site/app", &["--root", "..", "User.nvs"]);
    assert_eq!(rooted.status.code(), Some(0), "{}", self::stderr(&rooted));

    let missing = project.check_in("site/app", &["--root", "nowhere", "User.nvs"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(self::stderr(&missing).contains("`--root` needs a folder"));
}

/// A name of one segment is declared by no `autoload` map, so a class file
/// that names `Countable` gets the error alone, with no note about a map or
/// `--root`.
#[test]
fn a_name_no_map_could_declare_gets_no_note_about_a_map() {
    let project = Project::new("global-name");
    project.write(
        "Bag.nvs",
        "<?nvs\nclass Bag implements Countable {\n    \
         public function count(): int {\n        return 1;\n    }\n}\n",
    );

    let output = project.check(&["Bag.nvs"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("E0303"), "{stderr}");
    assert!(!stderr.contains("--root"), "{stderr}");
    assert!(!stderr.contains("`autoload` map"), "{stderr}");
}

/// A test file whose comment and string say `require` writes no `require` as
/// code, so it is plain and borrows its bootstrap's map.
#[test]
fn a_test_file_that_mentions_require_only_in_a_comment_borrows_its_bootstraps_map() {
    let project = Project::new("comment-require");
    site(&project);
    project.write(
        "tests/bootstrap.nvs",
        "<?nvs\nrequire '../site/main.nvs';\n",
    );
    project.write(
        "tests/UserTest.nvs",
        "<?nvs\n// The bootstrap does the require for this file.\nuse App\\User;\n\n\
         final class UserTest {\n    public function make(): User {\n        \
         echo \"no autoload here\\n\";\n        return new User();\n    }\n}\n",
    );

    let checked = project.check(&["tests/UserTest.nvs"]);
    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
}

/// The program of a class file sits in a folder `.gitignore` names. The search
/// walks the ignored folder the class file is in, so the program is found.
// covers: tools:cli/nvs-check
#[test]
fn a_class_file_in_an_ignored_folder_finds_the_program_beside_it() {
    let project = Project::new("ignored");
    project.write(".gitignore", "/addons/\n");
    project.write(
        "addons/Shop/public/index.nvs",
        "<?nvs\nautoload('../src', {prefix: 'Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse Shop\\Cart;\n\nnew Cart();\n",
    );
    project.write(
        "addons/Shop/src/Cart.nvs",
        "<?nvs\nnamespace Shop;\n\nclass Cart {\n    \
         public function total(): int {\n        return (new Price())->cents();\n    }\n}\n",
    );
    project.write(
        "addons/Shop/src/Price.nvs",
        "<?nvs\nnamespace Shop;\n\nclass Price {\n    \
         public function cents(): int {\n        return 100;\n    }\n}\n",
    );

    let checked = project.check(&["addons/Shop/src/Cart.nvs"]);
    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
}

/// The number `nvs check --count` printed for `kind`, such as `programs`.
fn counted(output: &Output, kind: &str) -> usize {
    let stderr = stderr(output);
    let line = stderr
        .lines()
        .find(|line| line.starts_with("compile:"))
        .unwrap_or_else(|| panic!("`--count` prints a `compile:` line: {stderr}"));
    line.split_whitespace()
        .find_map(|field| field.strip_prefix(kind)?.strip_prefix('='))
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("the `compile:` line counts `{kind}`: {line}"))
}

/// Four programs autoload one library, and only the last in path order maps
/// the class file's root. The search walks each program once, stops at the
/// last, reads each file of the tree at most twice (once to learn it is plain,
/// once as the library), and resolves at most ten paths per file.
/// Walked each in a new map, every program read the library again.
// covers: tools:cli/nvs-check
#[test]
fn a_class_file_check_walks_each_program_once() {
    let project = Project::new("walks-once");
    let library = ["Alpha", "Beta", "Gamma", "Delta"];
    for (at, name) in library.iter().enumerate() {
        let next = library.get(at + 1).map_or_else(String::new, |next| {
            format!(
                "\n    public function next(): {next} {{\n        return new {next}();\n    }}\n"
            )
        });
        project.write(
            &format!("lib/Framework/{name}.nvs"),
            &format!("<?nvs\nnamespace Framework;\n\nclass {name} {{{next}}}\n"),
        );
    }
    for program in ["a", "b", "c"] {
        project.write(
            &format!("{program}.nvs"),
            "<?nvs\nautoload('./lib/Framework', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\n\
             use Framework\\Alpha;\n\nnew Alpha();\n",
        );
    }
    project.write(
        "d.nvs",
        "<?nvs\nautoload('./lib/Framework', {prefix: 'Framework', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\nautoload('./app', {prefix: 'App', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\n\
         use App\\User;\n\nnew User();\n",
    );
    project.write(
        "app/User.nvs",
        "<?nvs\nnamespace App;\n\nuse Framework\\Alpha;\n\nclass User {\n    \
         public function framework(): Alpha {\n        return new Alpha();\n    }\n}\n",
    );
    let files = 4 + library.len() + 1;

    let checked = project.check(&["--count", "app/User.nvs"]);
    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
    assert_eq!(counted(&checked, "programs"), 4, "{}", stderr(&checked));
    let read = counted(&checked, "read");
    assert!(
        read <= 2 * files,
        "{read} reads for {files} files: {}",
        stderr(&checked)
    );
    // Today's count: each program's walk still resolves its own entry, its
    // roots and its probes, about nine per file here.
    let resolved = counted(&checked, "resolved");
    assert!(
        resolved <= 10 * files,
        "{resolved} resolutions for {files} files: {}",
        stderr(&checked)
    );
}

/// The class file's project is the folder of its nearest `nvs.toml`. A check
/// run from above it walks no program of another project.
#[test]
fn a_class_file_check_searches_only_its_own_project() {
    let project = Project::new("own-project");
    site(&project);
    project.write("site/nvs.toml", "");
    for other in ["one", "two", "three"] {
        project.write(
            &format!("other/{other}.nvs"),
            "<?nvs\nautoload('./lib', {prefix: 'Other', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\necho 1;\n",
        );
    }

    let checked = project.check(&["--count", "site/app/User.nvs"]);
    assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
    assert_eq!(counted(&checked, "programs"), 1, "{}", stderr(&checked));
}

/// A file that declares its own `autoload` is a program, and never borrows
/// another program's map.
#[test]
fn a_file_with_its_own_autoload_never_borrows() {
    let project = Project::new("own-map");
    site(&project);
    project.write("site/lib/.keep", "");
    project.write(
        "site/tool.nvs",
        "<?nvs\nautoload('./lib', {prefix: 'Lib', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\nuse App\\User;\n\nnew User();\n",
    );

    let output = project.check(&["site/tool.nvs"]);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("E0306") || stderr.contains("E0303"),
        "{stderr}"
    );
}
