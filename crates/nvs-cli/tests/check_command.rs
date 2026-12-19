//! `nvs check`: `no errors` and status `0` for a file that type-checks, every
//! diagnostic and status `1` for one that does not, and nothing run either
//! way, as `docs/reference/tools/10-cli.md` § *nvs check* states it.
//!
//! Through the built binary, because what is asserted is what an editor, a
//! pre-commit hook or CI reads off the command: its streams and its status.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A directory of the case's own under the target's scratch, emptied first,
/// so two cases running in parallel never share a fixture.
fn scratch(case: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("check-command")
        .join(case);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    dir
}

/// Runs `nvs check` with `args` from `dir`.
fn check_in(dir: &Path, args: &[&str]) -> Output {
    let data = nvs_repo::scratch_private("nvsdata");
    Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .arg("check")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the `nvs` binary this test was built beside runs")
}

const ORDER: &str = "<?nvs
class Order {
    public int $total = 0;
    public function add(int $n): void {
        $this->total = $this->total + $n;
    }
}
echo \"ran\\n\";
Order $o = new Order();
";

/// A file that type-checks prints `no errors` and nothing of its own; one
/// with two mistakes reports both, in source order, and the count, on
/// standard error.
// covers: tools:cli/nvs-check
#[test]
fn nvs_check_reports_every_diagnostic_and_runs_nothing() {
    let dir = scratch("good-and-bad");
    fs::write(dir.join("good.nvs"), format!("{ORDER}$o->add(7);\n")).unwrap();
    fs::write(
        dir.join("bad.nvs"),
        format!("{ORDER}$o->add(\"seven\");\necho $o->totl, \"\\n\";\n"),
    )
    .unwrap();

    let good = check_in(&dir, &["good.nvs"]);
    let stderr = String::from_utf8_lossy(&good.stderr);
    assert_eq!(good.status.code(), Some(0), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&good.stdout),
        "no errors\n",
        "the program's own `echo` never ran"
    );

    let bad = check_in(&dir, &["bad.nvs"]);
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert_eq!(bad.status.code(), Some(1), "{stderr}");
    assert!(
        bad.stdout.is_empty(),
        "neither `no errors` nor the program's output"
    );
    let first = stderr
        .find("error[E0401]")
        .expect("the argument of the wrong type");
    let second = stderr
        .find("error[E0405]")
        .expect("the property that does not exist");
    assert!(first < second, "diagnostics come in source order: {stderr}");
    assert!(
        stderr.contains("bad.nvs:10:9"),
        "the location is file:line:column: {stderr}"
    );
    assert!(stderr.contains("aborting due to 2 errors"), "{stderr}");
}

/// A directory is checked as the one program `nvs test` runs for it: a class
/// one file declares is known in the other, so the one wrong argument between
/// them is the one error, and with it fixed the directory has none.
// covers: tools:cli/nvs-check
#[test]
fn nvs_check_of_a_directory_checks_its_files_as_one_program() {
    let dir = scratch("directory");
    let app = dir.join("app");
    fs::create_dir_all(app.join("lib")).unwrap();
    fs::write(app.join("lib").join("order.nvs"), ORDER).unwrap();
    fs::write(
        app.join("use.nvs"),
        "<?nvs\nOrder $o = new Order();\n$o->add(\"seven\");\n",
    )
    .unwrap();

    let bad = check_in(&dir, &["app"]);
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert_eq!(bad.status.code(), Some(1), "{stderr}");
    assert!(!stderr.contains("could not read"), "{stderr}");
    assert!(stderr.contains("error[E0401]"), "{stderr}");
    assert!(stderr.contains("use.nvs:3:9"), "{stderr}");
    assert!(stderr.contains("aborting due to 1 error"), "{stderr}");

    fs::write(
        app.join("use.nvs"),
        "<?nvs\nOrder $o = new Order();\n$o->add(7);\n",
    )
    .unwrap();
    let good = check_in(&dir, &["app"]);
    let stderr = String::from_utf8_lossy(&good.stderr);
    assert_eq!(good.status.code(), Some(0), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&good.stdout), "no errors\n");
}

/// A file that is not UTF-8 is `E0006` at its first byte that is not, from
/// each command that reads a source file, and a file that is not there is
/// still the uncoded `could not read`.
#[test]
fn a_source_file_that_is_not_utf_8_is_e0006_at_its_first_bad_byte() {
    let dir = scratch("not-utf-8");
    // `0xE9` is `é` in Latin-1, and on its own it is not UTF-8.
    let mut bytes = b"<?nvs\necho 1;\n// caf".to_vec();
    bytes.extend_from_slice(&[0xE9, b'\n']);
    fs::write(dir.join("latin1.nvs"), bytes).unwrap();

    // `nvs fmt` exits `2` for a file it refused, and one it could not read is
    // refused (`rule:tooling/fmt-exit-status-says-what-it-found`).
    for (command, code) in [(&["check"][..], 1), (&["ast"], 1), (&["fmt", "--check"], 2)] {
        let data = nvs_repo::scratch_private("nvsdata");
        let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(&*data)
            .args(command)
            .arg("latin1.nvs")
            .current_dir(&dir)
            .output()
            .expect("the `nvs` binary this test was built beside runs");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "{command:?}: {stderr}");
        assert!(stderr.contains("error[E0006]"), "{command:?}: {stderr}");
        assert!(
            stderr.contains("latin1.nvs:3:7"),
            "{command:?} points at the byte: {stderr}"
        );
    }

    let missing = check_in(&dir, &["missing.nvs"]);
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert_eq!(missing.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("could not read"), "{stderr}");
    assert!(!stderr.contains("E0006"), "{stderr}");
}

/// A tree whose `nvs.toml` pins one extension: the `ledger` fixture's manifest and source over
/// the component `wat`, which exports none of the manifest's methods, plus a `good.nvs` that
/// calls it rightly and a `bad.nvs` that passes a string where it takes an `int`.
fn extension_tree(case: &str, wat: &str) -> PathBuf {
    let dir = scratch(case);
    let fixture = nvs_repo::path("tests/conformance/ext/fixtures/ledger");
    let manifest = fs::read(fixture.join("manifest.json")).expect("the fixture's manifest");
    let receipt = fs::read_to_string(fixture.join("source/Ledger/Receipt.nvs.src"))
        .expect("the fixture's source file");
    let source = format!(
        "{{\"source\": 1, \"files\": [{{\"path\": \"Ledger/Receipt.nvs\", \"text\": {receipt:?}}}]}}"
    );
    let component = wat::parse_str(wat).expect("the component's text parses");
    let nvsx = nvs_ext::pack::append_section(component, nvs_ext::section::MANIFEST, &manifest);
    let nvsx = nvs_ext::pack::append_section(nvsx, nvs_ext::section::SOURCE, source.as_bytes());
    fs::write(dir.join("shop.nvsx"), &nvsx).unwrap();
    fs::write(
        dir.join("nvs.toml"),
        format!(
            "[[extension]]\npath = 'shop.nvsx'\nsha256 = \"{}\"\n",
            nvs_ext::load::pin(&nvsx)
        ),
    )
    .unwrap();
    fs::write(
        dir.join("good.nvs"),
        "<?nvs\necho Shop\\Ledger::echoInt(7), \"\\n\";\necho Shop\\Ledger\\Receipt::line(\"Tea\", 250), \"\\n\";\n",
    )
    .unwrap();
    fs::write(
        dir.join("bad.nvs"),
        "<?nvs\necho Shop\\Ledger::echoInt(\"seven\"), \"\\n\";\n",
    )
    .unwrap();
    dir
}

/// A call into an extension of the tree's `[[extension]]` set is typed from its manifest, and a
/// class from the extension's source section resolves with no `autoload` line
/// (`rule:packaging/extension-calls-are-statically-typed`).
#[test]
fn nvs_check_types_an_extension_call_from_the_configured_set() {
    let dir = extension_tree("extension-set", "(component)");
    let good = check_in(&dir, &["good.nvs"]);
    let stderr = String::from_utf8_lossy(&good.stderr);
    assert_eq!(good.status.code(), Some(0), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&good.stdout), "no errors\n");
}

/// A wrong argument to an extension call is the `E0401` a `Core` call gives, at the call's line.
#[test]
fn nvs_check_refuses_a_wrong_argument_to_an_extension_call() {
    let dir = extension_tree("extension-wrong-argument", "(component)");
    let bad = check_in(&dir, &["bad.nvs"]);
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert_eq!(bad.status.code(), Some(1), "{stderr}");
    assert!(bad.stdout.is_empty(), "{stderr}");
    assert!(stderr.contains("error[E0401]"), "{stderr}");
    assert!(stderr.contains("bad.nvs:2:"), "{stderr}");
}

/// The commands that read the checked program and run nothing type it against the configured
/// extension set as `nvs check` and `nvs run` do: `nvs meta --json <entry>`, `nvs doc` and
/// `nvs build --openapi` each succeed on a program that calls an extension and refuse the wrong
/// argument with the same `E0401`, and `nvs config check --program` compiles the program
/// (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`, `main.rs`'s `front_end_stored`).
// covers: tools:cli/nvs-meta-json
// covers: lang:programs/doc-comments
// covers: tools:cli/nvs-build-openapi
// covers: tools:cli/nvs-config-check-and-nvs-config-dump
#[test]
fn the_reading_commands_type_an_extension_call_from_the_configured_set() {
    let dir = extension_tree("extension-reading-commands", "(component)");
    let data = nvs_repo::scratch_private("nvsdata");
    let nvs = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(&*data)
            .args(args)
            .current_dir(&dir)
            .output()
            .expect("the `nvs` binary this test was built beside runs")
    };
    let commands: [&[&str]; 3] = [
        &["meta", "--json"],
        &["doc", "--out", "pages"],
        &["build", "--openapi"],
    ];
    for command in commands {
        let good = nvs(&[command, &["good.nvs"]].concat());
        let stderr = String::from_utf8_lossy(&good.stderr);
        assert_eq!(good.status.code(), Some(0), "{command:?}: {stderr}");
        assert!(!stderr.contains("error["), "{command:?}: {stderr}");

        let bad = nvs(&[command, &["bad.nvs"]].concat());
        let stderr = String::from_utf8_lossy(&bad.stderr);
        assert_ne!(bad.status.code(), Some(0), "{command:?}: {stderr}");
        assert!(stderr.contains("error[E0401]"), "{command:?}: {stderr}");
        assert!(stderr.contains("bad.nvs:2:"), "{command:?}: {stderr}");
    }

    // `nvs config check --program` reads a program only to find the settings it reads, and a
    // program that does not compile is a note. So the case gives it a setting to judge: the
    // program compiles, and the setting no program reads is named.
    let toml = fs::read_to_string(dir.join("nvs.toml")).unwrap();
    fs::write(
        dir.join("nvs.toml"),
        format!("{toml}\n[settings]\nunread = 1\n"),
    )
    .unwrap();
    let audit = nvs(&["config", "check", "--program", "good.nvs"]);
    let stderr = String::from_utf8_lossy(&audit.stderr);
    let stdout = String::from_utf8_lossy(&audit.stdout);
    assert!(!stderr.contains("does not compile"), "{stdout}{stderr}");
    assert!(
        format!("{stdout}{stderr}").contains("settings.unread"),
        "{stdout}{stderr}"
    );
}

/// The component imports a function no host provides, so instantiating it fails: `nvs run`
/// cannot, and `nvs check` still types the program, because it reads only the manifest.
#[test]
fn nvs_check_never_instantiates_an_extension() {
    let dir = extension_tree(
        "extension-never-instantiated",
        "(component (import \"missing\" (func)))",
    );
    let good = check_in(&dir, &["good.nvs"]);
    let stderr = String::from_utf8_lossy(&good.stderr);
    assert_eq!(good.status.code(), Some(0), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&good.stdout), "no errors\n");

    let data = nvs_repo::scratch_private("nvsdata");
    let run = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["run", "good.nvs"])
        .current_dir(&dir)
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    assert_ne!(
        run.status.code(),
        Some(0),
        "running the program does instantiate the component, and fails: {}",
        String::from_utf8_lossy(&run.stderr)
    );
}

/// The numbers on a `compile:` line, by name, in the order printed.
fn compile_counts(stderr: &str) -> Vec<(String, u64)> {
    let line = stderr
        .lines()
        .find_map(|line| line.strip_prefix("compile: "))
        .unwrap_or_else(|| panic!("a `compile:` line on stderr: {stderr}"));
    line.split(' ')
        .map(|pair| pair.split_once('=').expect("`name=value`"))
        // `whole=hit` or `whole=miss` is a verdict, and `why=` names its cause.
        .filter(|(name, _)| *name != "whole" && *name != "why")
        .map(|(name, value)| (name.to_owned(), value.parse().expect("a whole number")))
        .collect()
}

/// `nvs check --count` prints one `compile:` line on stderr, stdout stays
/// `no errors`, and a program with more in it has more of every count.
/// `nvs run --count` prints the same line with the IR instructions added.
#[test]
fn check_count_prints_what_each_phase_produced() {
    let dir = scratch("count");
    fs::write(dir.join("small.nvs"), format!("{ORDER}$o->add(7);\n")).unwrap();
    let more = "$o->add(1);\necho $o->total + 2, \"\\n\";\n".repeat(20);
    fs::write(
        dir.join("large.nvs"),
        format!("{ORDER}{more}class Extra {{}}\n"),
    )
    .unwrap();

    let small = check_in(&dir, &["--count", "small.nvs"]);
    let stderr = String::from_utf8_lossy(&small.stderr);
    assert_eq!(small.status.code(), Some(0), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&small.stdout), "no errors\n");
    let small = compile_counts(&stderr);
    let names: Vec<&str> = small.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "tokens",
            "nodes",
            "names",
            "exprs",
            "resolved",
            "read",
            "listed",
            "settings",
            "programs",
            "loaded",
            "visited",
            "parsed",
            "stat",
            "store_reads",
            "store_writes",
            "hashed",
            "entries",
            "grants",
            "packages",
            "surfaces",
            "layouts",
            "declared",
            "cloned",
            "copied",
            "rows",
            "described",
            "retried",
            "compared",
            "merged",
            "records",
            "facts",
            "checked",
            "lowered"
        ],
        "{stderr}"
    );

    let large = check_in(&dir, &["--count", "large.nvs"]);
    let stderr = String::from_utf8_lossy(&large.stderr);
    assert_eq!(large.status.code(), Some(0), "{stderr}");
    let large = compile_counts(&stderr);
    for ((name, before), (_, after)) in small[..4].iter().zip(&large[..4]) {
        assert!(after > before, "{name}: {before} then {after}");
    }

    let without = check_in(&dir, &["small.nvs"]);
    assert!(
        !String::from_utf8_lossy(&without.stderr).contains("compile:"),
        "nothing is printed without the flag"
    );

    let data = nvs_repo::scratch_private("nvsdata");
    let run = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["run", "--count", "small.nvs"])
        .current_dir(&dir)
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{stderr}");
    let counts = compile_counts(&stderr);
    assert_eq!(
        counts[..4],
        small[..4],
        "the same front end, the same counts"
    );
    assert_eq!(counts[4].0, "ir", "{stderr}");
    assert!(counts[4].1 > 0, "{stderr}");
    assert!(stderr.contains("count: statements="), "{stderr}");
}

/// `nvs check --count` prints the file-system work after the compile counts,
/// and a two-file program's are exact: each file is read once, and each path
/// is resolved a fixed number of times, so a change that resolves or reads a
/// file again turns this red (`rule:testing/bench-counters`).
#[test]
fn count_reports_file_system_work() {
    let dir = scratch("count-files");
    fs::write(dir.join("nvs.toml"), "").unwrap();
    fs::write(
        dir.join("main.nvs"),
        "<?nvs\nrequire \"lib.nvs\";\nCounter $c = new Counter();\necho $c->total, \"\\n\";\n",
    )
    .unwrap();
    fs::write(
        dir.join("lib.nvs"),
        "<?nvs\nclass Counter {\n    public int $total = 0;\n}\n",
    )
    .unwrap();

    let out = check_in(&dir, &["--count", "main.nvs"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let counts = compile_counts(&stderr);
    let files: Vec<(&str, u64)> = counts[4..]
        .iter()
        .map(|(name, value)| (name.as_str(), *value))
        .collect();
    assert_eq!(
        files,
        [
            ("resolved", 6),
            ("read", 2),
            ("listed", 0),
            ("settings", 1),
            ("programs", 0),
            ("loaded", 2),
            ("visited", 0),
            ("parsed", 2),
            ("stat", 0),
            // Each file's record list, read before the check and again as its record is
            // written, and the check's program part. Each file's record and its list, each
            // file's check part and the program part.
            ("store_reads", 5),
            ("store_writes", 7),
            ("hashed", 2),
            // One program: its entry resolved, its grant table looked up and its packages
            // checked, once each, and the rows of its two files taken into its surfaces.
            ("entries", 1),
            ("grants", 1),
            ("packages", 1),
            ("surfaces", 2),
            // One layout per class: the exception tree's and the global interfaces', which every
            // program has, and the program's own. A check generates no code, so it declares no
            // function, reuses no lowered part and places no code.
            ("layouts", 33),
            ("declared", 0),
            ("cloned", 0),
            ("copied", 0),
            ("rows", 0),
            ("described", 0),
            ("retried", 0),
            ("compared", 0),
            ("merged", 2),
            ("records", 0),
            ("facts", 0),
            ("checked", 2),
            ("lowered", 2)
        ],
        "{stderr}"
    );
}

/// A directory of test files and a bootstrap that requires a library is one
/// program. Learning which file another one requires resolves the library's
/// path, not every file's. So each test file added costs the one resolution
/// that loads it and the two walks' and no more (`rule:testing/bench-counters`).
#[test]
fn a_directory_check_resolves_only_what_a_file_requires() {
    let resolved = |tests: u64| -> u64 {
        let dir = scratch(&format!("count-directory-{tests}"));
        fs::write(dir.join("nvs.toml"), "").unwrap();
        let under = dir.join("tests");
        fs::create_dir_all(&under).unwrap();
        fs::write(under.join("bootstrap.nvs"), "<?nvs\nrequire 'lib.nvs';\n").unwrap();
        fs::write(
            under.join("lib.nvs"),
            "<?nvs\nclass Counter {\n    public int $total = 0;\n}\n",
        )
        .unwrap();
        for at in 1..=tests {
            fs::write(
                under.join(format!("Test{at}.nvs")),
                format!(
                    "<?nvs\nfinal class Test{at} {{\n    public function total(): int {{\n        \
                     return (new Counter())->total;\n    }}\n}}\n"
                ),
            )
            .unwrap();
        }
        let out = check_in(&dir, &["--count", "tests"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{stderr}");
        compile_counts(&stderr)
            .iter()
            .find(|(name, _)| name == "resolved")
            .map(|(_, value)| *value)
            .unwrap_or_else(|| panic!("`--count` counts `resolved`: {stderr}"))
    };
    let (eight, sixteen) = (resolved(8), resolved(16));
    // Three per test file: one to load it before the walks, and one in each
    // walk for the entry's `require`. A file that requires nothing resolves no
    // directory, which made it six. Resolving every file to compare it with
    // what the bootstrap requires made it seven.
    assert_eq!(
        sixteen - eight,
        8 * 3,
        "{eight} for 8 test files, {sixteen} for 16"
    );
}

/// A class the program names is found by one probe of its `autoload` root, and
/// that probe is the one time its path is resolved (`rule:testing/bench-counters`).
/// The walk resolved each autoloaded file's directory again, which made it two.
#[test]
fn an_autoloaded_file_is_resolved_once() {
    let resolved = |classes: u64| -> u64 {
        let dir = scratch(&format!("count-autoload-{classes}"));
        fs::write(dir.join("nvs.toml"), "").unwrap();
        fs::create_dir_all(dir.join("lib")).unwrap();
        let mut main = String::from(
            "<?nvs\nautoload('./lib', {prefix: 'App', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n",
        );
        for at in 0..classes {
            fs::write(
                dir.join("lib").join(format!("C{at}.nvs")),
                format!(
                    "<?nvs\nnamespace App;\n\nfinal class C{at} {{\n    public int $v = {at};\n}}\n"
                ),
            )
            .unwrap();
            main.push_str(&format!("echo (new App\\C{at}())->v, \"\\n\";\n"));
        }
        fs::write(dir.join("main.nvs"), main).unwrap();
        let out = check_in(&dir, &["--count", "main.nvs"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{stderr}");
        compile_counts(&stderr)
            .iter()
            .find(|(name, _)| name == "resolved")
            .map(|(_, value)| *value)
            .unwrap_or_else(|| panic!("`--count` counts `resolved`: {stderr}"))
    };
    let (four, eight) = (resolved(4), resolved(8));
    assert_eq!(eight - four, 4, "{four} for 4 classes, {eight} for 8");
}

/// An uncached `nvs run` resolves each path its settings and its program name
/// once (`rule:testing/bench-counters`): `nvs.toml`, a CA file two `[db]`
/// blocks share, and the entry. The entry is resolved three times: once for its
/// `[[app]]` blocks, once for the key of the program's manifest, which the run
/// looks up before it compiles anything, and once by the compile, which keys
/// files in the verbatim form a Windows path takes. It was nine: the snapshot
/// resolved the entry twice, and each block checked the CA file again.
#[test]
fn a_run_resolves_each_settings_path_once() {
    let dir = scratch("count-run-settings");
    let block = |name: &str| {
        format!(
            "[db.{name}]\ndriver = \"postgres\"\nhost = \"127.0.0.1\"\nport = 5432\n\
             user = \"app\"\npassword = \"Example-Pw1\"\ndatabase = \"app\"\n\
             tls_ca_file = \"ca.crt\"\n\n"
        )
    };
    fs::write(
        dir.join("nvs.toml"),
        format!("{}{}", block("main"), block("second")),
    )
    .unwrap();
    fs::write(dir.join("ca.crt"), "").unwrap();
    fs::write(dir.join("main.nvs"), "<?nvs\necho 1;\n").unwrap();
    let data = nvs_repo::scratch_private("nvsdata");
    let run = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["run", "--count", "main.nvs"])
        .current_dir(&dir)
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{stderr}");
    let resolved = compile_counts(&stderr)
        .iter()
        .find(|(name, _)| name == "resolved")
        .map(|(_, value)| *value)
        .unwrap_or_else(|| panic!("`--count` counts `resolved`: {stderr}"));
    assert_eq!(resolved, 5, "{stderr}");
}

/// The require scan of a directory, its walk and the compile share one map, so
/// a directory check reads each file once (`rule:testing/bench-counters`). It
/// read each test file three times: once for the word `require`, once in the
/// walk and once in the compile.
#[test]
fn a_directory_check_reads_each_file_once() {
    let dir = scratch("count-directory-reads");
    fs::write(dir.join("nvs.toml"), "").unwrap();
    let under = dir.join("tests");
    fs::create_dir_all(under.join("deeper")).unwrap();
    fs::write(under.join("bootstrap.nvs"), "<?nvs\nrequire 'lib.nvs';\n").unwrap();
    fs::write(
        under.join("lib.nvs"),
        "<?nvs\nclass Counter {\n    public int $total = 0;\n}\n",
    )
    .unwrap();
    let mut files = 2;
    for (at, folder) in [(1, ""), (2, ""), (3, "deeper")] {
        fs::write(
            under.join(folder).join(format!("Test{at}.nvs")),
            format!(
                "<?nvs\nfinal class Test{at} {{\n    public function total(): int {{\n        \
                 return (new Counter())->total;\n    }}\n}}\n"
            ),
        )
        .unwrap();
        files += 1;
    }
    let out = check_in(&dir, &["--count", "tests"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    let read = compile_counts(&stderr)
        .iter()
        .find(|(name, _)| name == "read")
        .map(|(_, value)| *value)
        .unwrap_or_else(|| panic!("`--count` counts `read`: {stderr}"));
    assert_eq!(read, files, "{stderr}");
}

/// `rule:testing/bench-counters`: two counted runs of one program print the
/// same count line, collections included. The program makes cycles under a
/// small ceiling, so the in-flight collector runs, and `gc=` is not zero. The
/// first two runs have a cache each, so both compile the program cold. The
/// third reuses the first one's cache, so it loads the program warm. All three
/// run in one folder: under the ceiling, the length of the folder's path moves
/// the collections, and one byte more changed `bytes=` on Windows.
#[test]
fn two_counted_runs_with_a_collection_print_the_same_line() {
    let program = "<?nvs\nfinal class Node {\n    public lateinit Node $next;\n\n    \
                   public function constructor() {\n        $this->next = $this;\n    }\n}\n\n\
                   int $i = 0;\nfor (; $i < 100000; $i = $i + 1) {\n    var $a = new Node();\n    \
                   var $b = new Node();\n    $a->next = $b;\n    $b->next = $a;\n}\n\
                   echo \"done\\n\";\n";
    let dir = scratch("gc-count");
    fs::write(dir.join("nvs.toml"), "[limits]\nmemory = \"2M\"\n").unwrap();
    fs::write(dir.join("main.nvs"), program).unwrap();
    let line = |dir: &Path, data: &Path| {
        let run = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(data)
            .args(["run", "--count", "main.nvs"])
            .current_dir(dir)
            .output()
            .expect("the `nvs` binary this test was built beside runs");
        let stderr = String::from_utf8_lossy(&run.stderr).into_owned();
        assert_eq!(run.status.code(), Some(0), "{stderr}");
        assert_eq!(String::from_utf8_lossy(&run.stdout), "done\n", "{stderr}");
        stderr
            .lines()
            .find(|line| line.starts_with("count: "))
            .unwrap_or_else(|| panic!("no count line: {stderr}"))
            .to_owned()
    };

    let data = nvs_repo::scratch_private("nvsdata");
    let first = line(&dir, &data);
    assert!(
        !first.ends_with(" gc=0") && first.contains(" gc="),
        "the ceiling ran no collection: {first}"
    );
    let other_data = nvs_repo::scratch_private("nvsdata");
    assert_eq!(line(&dir, &other_data), first, "a second cold run");
    assert_eq!(line(&dir, &data), first, "a warm run");
}

/// `nvs run --count` starts no queue worker, whatever `[queue] workers` says:
/// a worker's turns would land in the counts. The SQLite file is the witness,
/// because the worker's connect is what creates it; the uncounted run first
/// shows that this configuration does start one.
#[test]
fn run_count_starts_no_queue_worker() {
    let config = "[db.jobs]\ndriver = \"sqlite\"\npath = \"jobs.db\"\n\n\
                  [queue]\nconnection = \"jobs\"\nworkers = 1\n";
    let program = "<?nvs\nCore\\Time::sleep(200ms);\necho \"done\\n\";\n";
    let run_in = |case: &str, count: bool| {
        let dir = scratch(case);
        fs::write(dir.join("nvs.toml"), config).unwrap();
        fs::write(dir.join("main.nvs"), program).unwrap();
        let data = nvs_repo::scratch_private("nvsdata");
        let mut command = Command::new(env!("CARGO_BIN_EXE_nvs"));
        command.arg("--data").arg(&*data).arg("run");
        if count {
            command.arg("--count");
        }
        let run = command
            .arg("main.nvs")
            .current_dir(&dir)
            .output()
            .expect("the `nvs` binary this test was built beside runs");
        let stderr = String::from_utf8_lossy(&run.stderr).into_owned();
        assert_eq!(run.status.code(), Some(0), "{stderr}");
        assert_eq!(String::from_utf8_lossy(&run.stdout), "done\n", "{stderr}");
        (dir.join("jobs.db").exists(), stderr)
    };

    let (opened, stderr) = run_in("queue-uncounted", false);
    assert!(
        opened,
        "an uncounted run started no worker to compare with: {stderr}"
    );
    let (opened, stderr) = run_in("queue-counted", true);
    assert!(!opened, "a counted run started a queue worker: {stderr}");
    assert!(!stderr.contains("queue worker"), "{stderr}");
}

/// A job `nvs run`'s worker claimed before the script ended runs to its end and is written back:
/// the script's exit stops the worker between jobs, never inside one. The script ends only once
/// the job is claimed, so the stop always lands while the job runs. The job throws, and the
/// worker's report of that throw on standard error is what shows the job reached its end.
#[test]
fn run_writes_back_a_job_its_worker_claimed_before_the_script_ended() {
    let dir = scratch("queue-claimed-at-stop");
    fs::write(
        dir.join("nvs.toml"),
        "[capabilities.script]\nspawn = [\"jobs/\"]\n\n[db.jobs]\ndriver = \"sqlite\"\n\
         path = \"jobs.db\"\n\n[queue]\nconnection = \"jobs\"\nworkers = 1\nmax_attempts = 1\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("jobs")).unwrap();
    fs::write(
        dir.join("jobs/slow.nvs"),
        "<?nvs\nCore\\Time::sleep(300ms);\nthrow new RuntimeError(\"finished\");\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.nvs"),
        "<?nvs\nvar $job = Core\\Queue::push(\"jobs/slow.nvs\");\nint $tries = 0;\n\
         while (Core\\Queue::status($job)->state() == Core\\Queue\\State::Pending && $tries < 3000) {\n\
         \x20   Core\\Time::sleep(10ms);\n    $tries = $tries + 1;\n}\n\
         if (Core\\Queue::status($job)->state() == Core\\Queue\\State::Claimed) {\n\
         \x20   echo \"claimed\\n\";\n} else {\n    echo \"not claimed\\n\";\n}\n",
    )
    .unwrap();

    let data = nvs_repo::scratch_private("nvsdata");
    let nvs = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(&*data)
            .args(args)
            .current_dir(&dir)
            .output()
            .expect("the `nvs` binary this test was built beside runs")
    };
    let migrated = nvs(&["queue", "migrate"]);
    assert!(
        migrated.status.success(),
        "`nvs queue migrate` failed: {}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    let run = nvs(&["run", "main.nvs"]);

    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "claimed\n",
        "the worker never claimed the job: {stderr}"
    );
    assert!(
        stderr.contains("slow.nvs` threw RuntimeError: finished"),
        "the job the worker held when the script ended did not run to its end: {stderr}"
    );
}

/// `nvs run` ends when its script does, even while a queue worker is still opening its
/// connection: the stop cancels the handshake instead of waiting for its deadline. The server
/// here takes the connection and the first message and never answers. The program ends only once
/// that server has seen the message, so the worker is mid-handshake when the script stops it. A
/// worker that waited instead would end at its deadline and print that it did not open.
#[test]
fn run_ends_without_waiting_for_a_queue_worker_still_connecting() {
    use std::io::Read;

    let dir = scratch("queue-worker-connecting");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a local port to listen on");
    let address = listener.local_addr().expect("the listener's address");
    let marker = dir.join("handshake-seen");
    let seen = marker.clone();
    let server = std::thread::spawn(move || {
        let Ok((mut conn, _)) = listener.accept() else {
            return;
        };
        let mut first = [0_u8; 8];
        if conn.read_exact(&mut first).is_ok() {
            fs::write(&seen, b"").expect("the scratch directory is writable");
            // Never answered: this read ends when the worker's side of the socket closes.
            let _ = conn.read_to_end(&mut Vec::new());
        }
    });
    fs::write(
        dir.join("nvs.toml"),
        format!(
            "[db.main]\ndriver = \"postgres\"\nhost = \"127.0.0.1\"\nport = {}\n\
             user = \"novis\"\npassword = \"unused\"\ndatabase = \"novis\"\n\n\
             [queue]\nconnection = \"main\"\nworkers = 1\n",
            address.port()
        ),
    )
    .unwrap();
    let path = marker.display().to_string().replace('\\', "/");
    fs::write(
        dir.join("main.nvs"),
        format!(
            "<?nvs\nint $tries = 0;\n\
             while (!Core\\IO::exists('{path}') && $tries < 3000) {{\n\
             \x20   Core\\Time::sleep(10ms);\n    $tries = $tries + 1;\n}}\n\
             if (Core\\IO::exists('{path}')) {{\n    echo \"done\\n\";\n}} else {{\n\
             \x20   echo \"no handshake\\n\";\n}}\n"
        ),
    )
    .unwrap();

    let data = nvs_repo::scratch_private("nvsdata");
    let run = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["run", "main.nvs"])
        .current_dir(&dir)
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    if !marker.exists() {
        // The worker never connected, so the server is still waiting to accept.
        let _ = std::net::TcpStream::connect(address);
    }
    server.join().expect("the server thread ends");

    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(0), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "done\n",
        "the worker never sent its first message: {stderr}"
    );
    assert!(
        !stderr.contains("queue worker"),
        "the run waited for the worker's handshake instead of cancelling it: {stderr}"
    );
}
