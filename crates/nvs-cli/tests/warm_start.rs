//! A new process starts from what the last one proved
//! (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`): `nvs check`, `nvs test`,
//! `nvs run`, `nvs build --compile` and a server's start read each file's record from the data
//! folder's store, and check, lower and emit only the files whose recorded reads moved.
//!
//! Every claim is a count, never a clock (`rule:programs/less-work-is-taken`): the `records=`,
//! `checked=` and `lowered=` of `--count`'s `compile:` line, and the `checked`, `lowered` and
//! `emitted` of a server's `program loaded` record. The trees are generated at 20 and 160 files,
//! because a count is exact at any size, and two sizes show it does not grow with the tree. The
//! run and the compiled build are counted on the large program (`large`), which has the shape a
//! framework has.
//!
//! The equivalence cases are the safety net: a warm process reports exactly what a cold one does
//! after every kind of edit, and a record that is damaged or names another environment is a miss.
//! A difference there is a read the record does not hold, never a reason to skip less.

mod large;

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// How long a server has to write its `program loaded` record before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// The two tree sizes: the same counts at both show the work does not grow with the tree.
const SIZES: [usize; 2] = [20, 160];

/// Every case's `nvs.toml`: a development server whose log is JSON, which carries a record's
/// counts, and whose timed check runs once an hour, so only the start compiles.
const CONFIG: &str = "[mode]\ndefault = \"development\"\n\n[log]\nformat = \"json\"\n\n\
                      [opcache]\nvalidate = \"hash\"\nrevalidate_freq = \"1h\"\nsettle = \"1m\"\n\n\
                      [server]\ndrain_timeout = \"5s\"\n";

/// Part `k` of a tree: a class whose one method adds `k` to its predecessor's, so every part
/// reads the signature of the one before it. `value` is what the method adds.
fn part(k: usize, value: usize) -> String {
    match k {
        0 => format!(
            "<?nvs\nclass Part0 {{\n    public static function value(): int {{\n        return {value};\n    }}\n}}\n"
        ),
        _ => format!(
            "<?nvs\nrequire './part{prev}.nvs';\n\nclass Part{k} {{\n    public static function value(): int {{\n        return Part{prev}::value() + {value};\n    }}\n}}\n",
            prev = k - 1
        ),
    }
}

/// A tree of `parts` parts, the program `app.nvs` that prints the last one's value, and the test
/// program `app_test.nvs` that checks it, in a fresh directory named for `case` and `parts`.
fn tree(case: &str, parts: usize) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join(format!("{case}-{parts}"));
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    for k in 0..parts {
        write(&dir, &format!("part{k}.nvs"), &part(k, k));
    }
    let last = parts - 1;
    write(
        &dir,
        "app.nvs",
        &format!("<?nvs\nrequire './part{last}.nvs';\n\necho Part{last}::value(), \"\\n\";\n"),
    );
    let sum: usize = (0..parts).sum();
    write(
        &dir,
        "app_test.nvs",
        &format!(
            "<?nvs\nrequire './part{last}.nvs';\n\nuse Core\\Test;\n\nfinal class PartTest {{\n    #[Test]\n    public function addsEveryPart(): void {{\n        Test::assertSame(Part{last}::value(), {sum});\n    }}\n}}\n"
        ),
    );
    write(&dir, "nvs.toml", CONFIG);
    dir
}

/// Writes `text` to `name` in `dir`, by one rename, so no reader sees half a file.
fn write(dir: &Path, name: &str, text: &str) {
    let temp = dir.join(format!(".{name}.tmp"));
    fs::write(&temp, text).expect("the case's directory takes a file");
    fs::rename(&temp, dir.join(name)).expect("the case's file is replaced");
}

/// Runs `nvs` with `args` in `dir`, with `data` as its data folder.
fn nvs(dir: &Path, data: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(data)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs")
}

/// The count `field` of the `compile:` line `--count` printed on `out`'s standard error.
fn compiled(out: &Output, field: &str) -> usize {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let line = stderr
        .lines()
        .find_map(|line| line.strip_prefix("compile: "))
        .unwrap_or_else(|| panic!("a `compile:` line on stderr: {stderr}"));
    line.split(' ')
        .find_map(|pair| pair.strip_prefix(&format!("{field}=")))
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("the `compile:` line has no `{field}` count: {line}"))
}

/// The count `field` of a JSON log record, written as `"field":N`.
fn recorded(record: &str, field: &str) -> usize {
    let at = format!("\"{field}\":");
    let rest = &record[record
        .find(&at)
        .unwrap_or_else(|| panic!("the record has no `{field}` count: {record}"))
        + at.len()..];
    rest.chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or_else(|_| panic!("`{field}` is a whole number: {record}"))
}

/// `nvs check --count app.nvs` in `dir`, which must pass.
fn check(dir: &Path, data: &Path) -> Output {
    let out = nvs(dir, data, &["check", "--count", "app.nvs"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// A second `nvs check` of a tree nothing changed checks no file: every file's diagnostics come
/// from its record. The first check of a fresh data folder checks every file.
#[test]
fn a_second_check_of_an_unchanged_tree_checks_no_file() {
    for parts in SIZES {
        let dir = tree("check", parts);
        let data = nvs_repo::scratch_private("warm-check");
        let cold = check(&dir, &data);
        assert_eq!(compiled(&cold, "checked"), parts + 1, "every file, cold");
        let warm = check(&dir, &data);
        assert_eq!(
            compiled(&warm, "checked"),
            0,
            "no file, warm, at {parts} parts"
        );
        assert_eq!(warm.stdout, cold.stdout, "the same report");
        drop(fs::remove_dir_all(&dir));
    }
}

/// A second `nvs test` of a tree nothing changed checks no file, and its test still passes.
#[test]
fn a_second_test_run_of_an_unchanged_tree_checks_no_file() {
    for parts in SIZES {
        let dir = tree("test", parts);
        let data = nvs_repo::scratch_private("warm-test");
        let run = || {
            let out = nvs(&dir, &data, &["test", "--count", "app_test.nvs"]);
            assert_eq!(
                out.status.code(),
                Some(0),
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            out
        };
        assert_eq!(compiled(&run(), "checked"), parts + 1, "every file, cold");
        assert_eq!(
            compiled(&run(), "checked"),
            0,
            "no file, warm, at {parts} parts"
        );
        drop(fs::remove_dir_all(&dir));
    }
}

/// `nvs test` loads its files in another order than `nvs run`, and reads the records the run
/// wrote. It checks only the test file, which the run never loaded.
#[test]
fn a_test_after_a_run_checks_no_unchanged_file() {
    for parts in SIZES {
        let dir = tree("run-then-test", parts);
        let data = nvs_repo::scratch_private("warm-run-then-test");
        let run = passes(&dir, &data, &["run", "--count", "app.nvs"]);
        assert_eq!(compiled(&run, "checked"), parts + 1, "every file, cold");
        let test = passes(&dir, &data, &["test", "--count", "app_test.nvs"]);
        let line = String::from_utf8_lossy(&test.stderr);
        assert_eq!(
            compiled(&test, "records"),
            parts,
            "every part's record: {line}"
        );
        assert_eq!(compiled(&test, "checked"), 1, "the test file alone: {line}");
        drop(fs::remove_dir_all(&dir));
    }
}

/// `nvs check <folder>` loads the folder's files in its own order, and reads the records a check
/// of the program wrote. It checks only the test file and the folder's generated entry, which
/// the program check never loaded.
#[test]
fn a_folder_check_after_a_program_check_checks_no_unchanged_file() {
    for parts in SIZES {
        let dir = tree("check-then-folder", parts);
        let data = nvs_repo::scratch_private("warm-check-then-folder");
        let program = check(&dir, &data);
        assert_eq!(compiled(&program, "checked"), parts + 1, "every file, cold");
        let folder = nvs(&dir, &data, &["check", "--count", "."]);
        let line = String::from_utf8_lossy(&folder.stderr);
        assert_eq!(folder.status.code(), Some(0), "{line}");
        assert_eq!(
            compiled(&folder, "records"),
            parts + 1,
            "every record: {line}"
        );
        assert_eq!(
            compiled(&folder, "checked"),
            2,
            "the test file and the entry: {line}"
        );
        drop(fs::remove_dir_all(&dir));
    }
}

/// After an edit inside one method's body, a second `nvs test` checks and lowers that one file.
/// The edit keeps the method's value, so the test still passes. Every other file's test part
/// comes from the store.
#[test]
fn a_body_edit_between_two_test_runs_lowers_one_file() {
    for parts in SIZES {
        let dir = tree("test-body", parts);
        let data = nvs_repo::scratch_private("warm-test-body");
        let cold = passes(&dir, &data, &["test", "--count", "app_test.nvs"]);
        assert_eq!(compiled(&cold, "lowered"), parts + 1, "every file, cold");
        let swapped = part(5, 5).replace("Part4::value() + 5", "5 + Part4::value()");
        write(&dir, "part5.nvs", &swapped);
        let warm = passes(&dir, &data, &["test", "--count", "app_test.nvs"]);
        let line = String::from_utf8_lossy(&warm.stderr);
        assert_eq!(compiled(&warm, "checked"), 1, "the edited file: {line}");
        assert_eq!(compiled(&warm, "lowered"), 1, "the edited file: {line}");
        drop(fs::remove_dir_all(&dir));
    }
}

/// After each kind of edit, an `nvs test` that starts from the last one's records and test parts
/// reports what one with an empty data folder reports: the same status, report and diagnostics.
#[test]
fn a_warm_test_run_reports_what_a_cold_one_does_after_every_kind_of_edit() {
    let run = |dir: &Path, data: &Path| {
        let out = nvs(dir, data, &["test", "app_test.nvs"]);
        (
            out.status.code(),
            untimed(&String::from_utf8_lossy(&out.stdout)),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for parts in SIZES {
        let dir = tree("test-oracle", parts);
        let warm = nvs_repo::scratch_private("warm-test-oracle");
        run(&dir, &warm);
        for (kind, files) in edits(parts) {
            for (name, text) in &files {
                write(&dir, name, text);
            }
            let cold = nvs_repo::scratch_private("cold-test-oracle");
            assert_eq!(
                run(&dir, &cold),
                run(&dir, &warm),
                "nvs test after {kind}, at {parts} parts"
            );
        }
        drop(fs::remove_dir_all(&dir));
    }
}

/// `report`, a test report, with each duration, such as `0.4 ms`, written as `_ ms`. Two runs
/// of one suite take different times and report the same results.
fn untimed(report: &str) -> String {
    let words: Vec<&str> = report.split(' ').collect();
    words
        .iter()
        .enumerate()
        .map(|(at, word)| {
            let unit = words.get(at + 1).map(|next| next.trim_end());
            let timed = matches!(unit, Some("ms" | "s" | "µs")) && word.parse::<f64>().is_ok();
            if timed { "_" } else { word }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A fresh directory named for `case` with the large program in it, and the number of its files.
fn large_tree(case: &str) -> (PathBuf, usize) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join(format!("large-{case}"));
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    let files = large::write(&dir, large::COPIES);
    write(&dir, "nvs.toml", CONFIG);
    (dir, files)
}

/// `nvs` with `args` in `dir` over `data`, which must pass.
fn passes(dir: &Path, data: &Path, args: &[&str]) -> Output {
    let out = nvs(dir, data, args);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

/// A second `nvs run` of the large program, unchanged, checks no file: the store gives every
/// file's record, and the program prints what the cold run printed.
///
/// The second run names the entry `./app.nvs`. That way of starting the program has no manifest
/// yet, so this run misses it and starts from the records alone.
#[test]
fn a_warm_run_checks_no_file() {
    let (dir, files) = large_tree("run");
    let data = nvs_repo::scratch_private("warm-run");
    let cold = passes(&dir, &data, &["run", "--count", "app.nvs"]);
    assert_eq!(compiled(&cold, "checked"), files, "every file, cold");
    assert_eq!(compiled(&cold, "records"), 0, "an empty store, cold");
    let warm = passes(&dir, &data, &["run", "--count", "./app.nvs"]);
    assert_eq!(compiled(&warm, "checked"), 0, "no file, warm");
    assert_eq!(
        compiled(&warm, "records"),
        files,
        "one record per file, warm"
    );
    assert_eq!(warm.stdout, b"ready\n", "the same output");
    drop(fs::remove_dir_all(&dir));
}

/// The `whole=` field of the `compile:` line `--count` printed on `out`'s standard error.
fn whole(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    stderr
        .lines()
        .find_map(|line| line.strip_prefix("compile: whole="))
        .and_then(|rest| rest.split(' ').next())
        .unwrap_or_else(|| panic!("a `compile: whole=` line on stderr: {stderr}"))
        .to_owned()
}

/// A repeated `nvs run` of an unchanged program takes its manifest, and parses, checks and
/// lowers nothing. Each way of writing the entry has its own manifest, so two callers that
/// write it differently both hit once each has started once, in any order.
#[test]
fn each_way_of_starting_a_run_takes_its_own_manifest() {
    let parts = 3;
    let dir = tree("starts", parts);
    let data = nvs_repo::scratch_private("warm-starts");
    let run = |entry| passes(&dir, &data, &["run", "--count", entry]);
    let cold = run("app.nvs");
    assert_eq!(whole(&cold), "miss", "cold");
    assert_eq!(
        whole(&run("./app.nvs")),
        "miss",
        "the first start written this way"
    );
    for entry in ["app.nvs", "./app.nvs", "app.nvs", "./app.nvs"] {
        let warm = run(entry);
        assert_eq!(whole(&warm), "hit", "{entry}, warm");
        for field in ["tokens", "checked", "lowered"] {
            assert_eq!(compiled(&warm, field), 0, "{field} of {entry}, warm");
        }
        assert_eq!(warm.stdout, cold.stdout, "the same output");
    }
    drop(fs::remove_dir_all(&dir));
}

/// The `why=` field of the `compile:` line `--count` printed on `out`'s standard error: the
/// cause of a miss.
fn why(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr);
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix("compile: "))
        .flat_map(|line| line.split(' '))
        .find_map(|pair| pair.strip_prefix("why="))
        .unwrap_or_else(|| panic!("a `why=` field on the `compile:` line: {stderr}"))
        .to_owned()
}

/// The `compile: no manifest written:` line `--count` printed on `out`'s standard error, past
/// its prefix, or `None` where the start wrote its manifest.
fn unwritten(out: &Output) -> Option<String> {
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .find_map(|line| line.strip_prefix("compile: no manifest written: "))
        .map(str::to_owned)
}

/// Under `--count`, a run that misses its manifest names the cause: `none` before any start
/// wrote one, and the source file an edit moved, relative to the working directory, after it.
#[test]
fn a_whole_program_miss_names_its_cause() {
    let parts = 3;
    let dir = tree("why", parts);
    let data = nvs_repo::scratch_private("warm-why");
    let run = || passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let cold = run();
    assert_eq!(whole(&cold), "miss", "cold");
    assert_eq!(why(&cold), "none", "no start wrote a manifest yet");
    assert_eq!(unwritten(&cold), None, "the cold run writes its manifest");
    assert_eq!(whole(&run()), "hit", "warm");
    write(&dir, "part1.nvs", &part(1, 5));
    let edited = run();
    assert_eq!(whole(&edited), "miss", "after the edit");
    assert_eq!(why(&edited), "changed:part1.nvs", "the edited file");
    assert_eq!(whole(&run()), "hit", "the edited run wrote a new manifest");
    drop(fs::remove_dir_all(&dir));
}

/// Under `--count`, a run whose code the store does not keep writes no manifest and says why,
/// so its next start misses for having none.
#[test]
fn a_run_that_writes_no_manifest_says_why() {
    let dir = tree("unwritten", 2);
    let scratch = nvs_repo::scratch_private("warm-unwritten");
    let data: &Path = &scratch;
    let run = || {
        let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(data)
            .args(["run", "--count", "app.nvs"])
            .current_dir(&dir)
            .env("NOVIS_NO_IN_PLACE", "1")
            .stdin(Stdio::null())
            .output()
            .expect("the `nvs` binary this test was built beside runs");
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    };
    for pass in ["first", "second"] {
        let out = run();
        assert_eq!(why(&out), "none", "{pass} run");
        assert_eq!(
            unwritten(&out).as_deref(),
            Some("not-stored:no-in-place"),
            "{pass} run"
        );
    }
    drop(fs::remove_dir_all(&dir));
}

/// Two variables of the environment change the code a program compiles to. A start at another
/// optimisation level takes no manifest of this one and has its own from then on. A start that
/// tests each value's type takes none and writes none, because the stored code has no such test.
/// `nvs run` and `nvs test` do the same.
#[test]
fn a_start_with_other_code_takes_no_manifest_of_this_one() {
    let dir = tree("other-code", 2);
    let scratch = nvs_repo::scratch_private("warm-other-code");
    let data: &Path = &scratch;
    for args in [
        ["run", "--count", "app.nvs"],
        ["test", "--count", "app_test.nvs"],
    ] {
        let command = args[0];
        let start = |variable: Option<(&str, &str)>| {
            let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
                .arg("--data")
                .arg(data)
                .args(args)
                .current_dir(&dir)
                .env_remove("NOVIS_OPT_LEVEL")
                .env_remove("NOVIS_CHECK_TYPES")
                .envs(variable)
                .stdin(Stdio::null())
                .output()
                .expect("the `nvs` binary this test was built beside runs");
            assert_eq!(
                out.status.code(),
                Some(0),
                "{command}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            out
        };
        let level = Some(("NOVIS_OPT_LEVEL", "none"));
        assert_eq!(whole(&start(None)), "miss", "{command}, cold");
        assert_eq!(whole(&start(None)), "hit", "{command}, warm");
        assert_eq!(whole(&start(level)), "miss", "{command}, the other level");
        assert_eq!(whole(&start(level)), "hit", "{command}, that level again");
        let checked = start(Some(("NOVIS_CHECK_TYPES", "1")));
        assert!(
            unwritten(&checked).is_some_and(|why| why.starts_with("not-whole:")),
            "{command}, with the type tests: {}",
            String::from_utf8_lossy(&checked.stderr)
        );
        assert_eq!(whole(&start(None)), "hit", "{command}, its own is kept");
    }
    drop(fs::remove_dir_all(&dir));
}

/// A program that uses a built-in component's class reads that component's Novis source, which
/// the binary carries and no file on disk holds. Its first run still writes a manifest and a
/// lowered part for every file, so its second run takes the manifest, and a run after an edit of
/// the entry lowers the entry alone.
#[test]
fn a_program_that_uses_a_component_written_in_novis_takes_its_manifest() {
    let dir = tree("carried", 1);
    write(
        &dir,
        "app.nvs",
        "<?nvs\nuse Novis\\Intl\\Collator;\n\necho Core\\Str::join(Collator::sort(['b', 'a'], 'en'), ','), \"\\n\";\n",
    );
    let data = nvs_repo::scratch_private("warm-carried");
    let run = || passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let cold = run();
    assert_eq!(unwritten(&cold), None, "the cold run writes its manifest");
    assert!(
        compiled(&cold, "lowered") > 1,
        "the component's source is lowered too"
    );
    let warm = run();
    assert_eq!(whole(&warm), "hit", "warm");
    assert_eq!(compiled(&warm, "lowered"), 0, "warm");
    assert_eq!(warm.stdout, cold.stdout, "the same output");
    write(
        &dir,
        "app.nvs",
        "<?nvs\nuse Novis\\Intl\\Collator;\n\necho Core\\Str::join(Collator::sort(['b', 'a'], 'en'), ';'), \"\\n\";\n",
    );
    let edited = run();
    assert_eq!(why(&edited), "changed:app.nvs", "after the edit");
    assert_eq!(compiled(&edited, "lowered"), 1, "the entry alone");
    assert_eq!(edited.stdout, b"a;b\n", "the edited output");
    assert_eq!(whole(&run()), "hit", "the edited run wrote a new manifest");
    drop(fs::remove_dir_all(&dir));
}

/// Deletes every program list (`NVSL`) and manifest (`NVSM`) under `dir`, as a store that ran
/// out of room may, and returns how many it deleted. The lowered parts stay.
fn forget_programs(dir: &Path) -> usize {
    /// Where a payload's magic is in an artifact, after the store's header.
    const MAGIC_AT: usize = 78;
    let mut gone = 0;
    for entry in fs::read_dir(dir).expect("the store's folder is read") {
        let path = entry.expect("an entry of the store is read").path();
        if path.is_dir() {
            gone += forget_programs(&path);
            continue;
        }
        let bytes = fs::read(&path).expect("an artifact is read");
        if matches!(bytes.get(MAGIC_AT..MAGIC_AT + 4), Some(b"NVSL" | b"NVSM")) {
            fs::remove_file(&path).expect("an artifact is deleted");
            gone += 1;
        }
    }
    gone
}

/// Where the store has the lowered parts of a program and lost its list and its manifest, the
/// next start lowers every file again. That lowering has the facts of every file, a built-in
/// component's own source included, so `nvs run` prints what its first run printed, and
/// `nvs test` passes.
#[test]
fn a_program_that_uses_a_component_runs_after_the_store_lost_its_list() {
    let dir = tree("carried-lost", 1);
    write(
        &dir,
        "app.nvs",
        "<?nvs\nuse Novis\\Intl\\Collator;\n\necho Core\\Str::join(Collator::sort(['b', 'a'], 'en'), ','), \"\\n\";\n",
    );
    write(
        &dir,
        "collate_test.nvs",
        "<?nvs\nuse Novis\\Intl\\Collator;\n\nuse Core\\Test;\n\nfinal class CollateTest {\n    #[Test]\n    public function sorts(): void {\n        Test::assertSame(Core\\Str::join(Collator::sort(['b', 'a'], 'en'), ','), 'a,b');\n    }\n}\n",
    );
    let data = nvs_repo::scratch_private("warm-carried-lost");
    for args in [
        ["run", "--count", "app.nvs"],
        ["test", "--count", "collate_test.nvs"],
    ] {
        let command = args[0];
        let cold = passes(&dir, &data, &args);
        assert!(forget_programs(&data) > 0, "{command}: a list to lose");
        let again = passes(&dir, &data, &args);
        assert_eq!(whole(&again), "miss", "{command}: the manifest is gone");
        assert!(
            compiled(&again, "lowered") > 1,
            "{command}: every file is lowered again"
        );
        if command == "run" {
            assert_eq!(again.stdout, cold.stdout, "the same output");
        }
    }
    drop(fs::remove_dir_all(&dir));
}

/// The `nvsx.toml` of the extension `Shop\Geo`, whose Novis source is in `nvs/`.
const GEO_NVSX_TOML: &str = r#"class = "Shop\\Geo"
interface = "shop:geo/api"
module = "geo.wasm"
source = "nvs"

[[methods]]
signature = "distanceKm(string $from, bool $round): float"
help = "The distance to a place, in kilometres."
"#;

/// The WIT of the interface [`GEO_NVSX_TOML`] names.
const GEO_WIT: &str = r"package shop:geo;

interface api {
    use nvs:ext/types@1.0.0.{error};

    distance-km: func(%from: string, round: bool) -> result<f64, error>;
}
";

/// A component exporting `shop:geo/api`, written by hand as a bindings generator would write it.
/// The program below calls only the extension's Novis source, never this.
const GEO_COMPONENT: &str = r#"(component
  (import "nvs:ext/types@1.0.0" (instance $types
    (type $e (variant (case "invalid" string) (case "parse" string) (case "runtime" string)))
    (export "error" (type (eq $e)))))
  (alias export $types "error" (type $error))
  (core module $m
    (memory (export "memory") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) i32.const 8)
    (func (export "distance-km") (param i32 i32 i32) (result i32) i32.const 16))
  (core instance $i (instantiate $m))
  (alias core export $i "memory" (core memory $mem))
  (alias core export $i "realloc" (core func $realloc))
  (func $f (param "from" string) (param "round" bool) (result (result f64 (error $error)))
    (canon lift (core func $i "distance-km") (memory $mem) (realloc $realloc)))
  (instance $api (export "distance-km" (func $f)))
  (export "shop:geo/api" (instance $api)))"#;

/// Packs the extension `Shop\Geo` with `nvs ext build`, its source file `Geo/Units.nvs` holding a
/// class `Shop\Geo\Units` whose `name()` returns `unit`, puts it into `dir` as `geo.nvsx` by
/// one rename, and pins it in `dir`'s `nvs.toml`.
fn geo_extension(dir: &Path, data: &Path, unit: &str) {
    let project = dir.with_extension("geo");
    drop(fs::remove_dir_all(&project));
    fs::create_dir_all(project.join("wit")).expect("the project folder is made");
    fs::create_dir_all(project.join("nvs").join("Geo")).expect("the source folder is made");
    write(&project, "nvsx.toml", GEO_NVSX_TOML);
    write(&project.join("wit"), "geo.wit", GEO_WIT);
    fs::write(
        project.join("geo.wasm"),
        wat::parse_str(GEO_COMPONENT).expect("the test component compiles"),
    )
    .expect("the module is written");
    write(
        &project.join("nvs").join("Geo"),
        "Units.nvs",
        &format!(
            "<?nvs\nnamespace Shop\\Geo;\n\nclass Units {{\n    public static function name(): string {{\n        return \"{unit}\";\n    }}\n}}\n"
        ),
    );
    passes(&project, data, &["--no-init", "ext", "build"]);
    let bytes = fs::read(project.join("geo.nvsx")).expect("the `.nvsx` is written");
    let temp = dir.join(".geo.nvsx.tmp");
    fs::write(&temp, &bytes).expect("the `.nvsx` is copied");
    fs::rename(&temp, dir.join("geo.nvsx")).expect("the `.nvsx` is replaced");
    write(
        dir,
        "nvs.toml",
        &format!(
            "{CONFIG}\n[[extension]]\npath = 'geo.nvsx'\nsha256 = \"{}\"\n",
            nvs_ext::load::pin(&bytes)
        ),
    );
    drop(fs::remove_dir_all(&project));
}

/// A program that uses a class from an `[[extension]]` entry's Novis source reads a file no
/// path on disk holds. Its first run still writes a manifest and a lowered part for every file,
/// so its second run takes the manifest. Once the extension's source is edited, the next run
/// misses and prints the new text, and the run after it hits again.
#[test]
fn a_program_that_uses_an_extension_s_novis_source_takes_its_manifest() {
    let dir = tree("extension-source", 1);
    let data = nvs_repo::scratch_private("warm-extension-source");
    write(
        &dir,
        "app.nvs",
        "<?nvs\nuse Shop\\Geo\\Units;\n\necho Units::name(), \"\\n\";\n",
    );
    geo_extension(&dir, &data, "km");
    let run = || passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let cold = run();
    assert_eq!(unwritten(&cold), None, "the cold run writes its manifest");
    assert_eq!(
        compiled(&cold, "lowered"),
        2,
        "the entry and the carried file"
    );
    assert_eq!(cold.stdout, b"km\n", "the cold output");
    let warm = run();
    assert_eq!(whole(&warm), "hit", "warm");
    assert_eq!(compiled(&warm, "lowered"), 0, "warm");
    assert_eq!(warm.stdout, cold.stdout, "the same output");
    geo_extension(&dir, &data, "mi");
    // The new `.nvsx` has another pin, and the pin is in the store's key, so the start finds
    // no manifest under its key and no lowered part. The manifest's own check of the carried
    // text is the unit test `a_file_an_extension_carries_is_checked_against_the_checking_start_s_set`.
    let edited = run();
    assert_eq!(why(&edited), "none", "after the extension's source moved");
    assert_eq!(compiled(&edited, "lowered"), 2, "every file");
    assert_eq!(edited.stdout, b"mi\n", "the edited output");
    let again = run();
    assert_eq!(whole(&again), "hit", "the edited run wrote a new manifest");
    assert_eq!(again.stdout, b"mi\n", "the edited output from the manifest");
    // The store has the lowered parts and no list, so every file is lowered again.
    assert!(forget_programs(&data) > 0, "the store had a list to lose");
    let recovered = run();
    assert_eq!(compiled(&recovered, "lowered"), 2, "every file again");
    assert_eq!(recovered.stdout, b"mi\n", "the same output with no list");
    drop(fs::remove_dir_all(&dir));
}

/// A program whose `autoload` path has a `*` and a folder after it, such as
/// `./packages/*/src`, checks that each matched folder exists. Its first run still writes a
/// manifest, so its second run takes it. Once a matched folder is gone, the next run misses and
/// names that folder, even where the program uses no class from it.
#[test]
fn a_program_that_discovers_its_packages_takes_its_manifest() {
    let dir = tree("discovered", 1);
    let src = dir.join("packages").join("Shop").join("src");
    fs::create_dir_all(&src).expect("the case's directory takes a folder");
    write(
        &src,
        "Cart.nvs",
        "<?nvs\nnamespace Shop;\n\nclass Cart {\n    public static function total(): int {\n        return 3;\n    }\n}\n",
    );
    let unused = dir.join("packages").join("Blog").join("src");
    fs::create_dir_all(&unused).expect("the case's directory takes a folder");
    write(
        &unused,
        "Post.nvs",
        "<?nvs\nnamespace Blog;\n\nclass Post {}\n",
    );
    write(
        &dir,
        "app.nvs",
        "<?nvs\nautoload('./packages/*/src', { code: true });\n\necho Shop\\Cart::total(), \"\\n\";\n",
    );
    let data = nvs_repo::scratch_private("warm-discovered");
    let run = || nvs(&dir, &data, &["run", "--count", "app.nvs"]);
    let cold = run();
    assert_eq!(
        cold.stdout,
        b"3\n",
        "{}",
        String::from_utf8_lossy(&cold.stderr)
    );
    assert_eq!(unwritten(&cold), None, "the cold run writes its manifest");
    let warm = run();
    assert_eq!(whole(&warm), "hit", "warm");
    assert_eq!(compiled(&warm, "lowered"), 0, "warm");
    assert_eq!(warm.stdout, cold.stdout, "the same output");
    fs::rename(&unused, dir.join("packages").join("Blog").join("lib"))
        .expect("the case's folder is renamed");
    let moved = run();
    assert_eq!(
        why(&moved),
        format!(
            "file:{}",
            Path::new("packages").join("Blog").join("src").display()
        ),
        "the folder that is gone"
    );
    assert_eq!(moved.stdout, cold.stdout, "the same output");
    drop(fs::remove_dir_all(&dir));
}

/// A link the program's code is reached through is switched to another folder, and the old
/// folder stays as it was. The next start runs the new code, for each way a program reaches a
/// file: a `require`, an `autoload` root and a folder a `*` matches below the link. A start
/// with the link unchanged takes its manifest.
#[test]
fn a_switched_link_misses_the_manifest_and_runs_the_new_code() {
    let class = |release: &str| {
        format!(
            "<?nvs\nnamespace Shop;\n\nclass Cart {{\n    public static function release(): string {{\n        return \"{release}\";\n    }}\n}}\n"
        )
    };
    for (name, app) in [
        ("require", "require 'lib/part.nvs';\n"),
        (
            "root",
            "autoload('./lib/Shop', { prefix: 'Shop', code: true });\necho Shop\\Cart::release();\n",
        ),
        (
            "glob",
            "autoload('./lib/*', { code: true });\necho Shop\\Cart::release();\n",
        ),
    ] {
        let dir = nvs_repo::scratch_private(&format!("warm-link-{name}"));
        let data = nvs_repo::scratch_private(&format!("warm-link-{name}-data"));
        for release in ["one", "two"] {
            let folder = dir.join("releases").join(release);
            let shop = folder.join("Shop");
            fs::create_dir_all(&shop).expect("the release folder is made");
            write(
                &folder,
                "part.nvs",
                &format!("<?nvs\necho \"{release}\";\n"),
            );
            write(&shop, "Cart.nvs", &class(release));
        }
        write(&dir, "app.nvs", &format!("<?nvs\n{app}"));
        let link = dir.join("lib");
        nvs_repo::link_dir(&dir.join("releases").join("one"), &link);
        let run = || passes(&dir, &data, &["run", "--count", "app.nvs"]);
        let cold = run();
        assert_eq!(unwritten(&cold), None, "{name}: the manifest is written");
        assert_eq!(cold.stdout, b"one", "{name}, cold");
        assert_eq!(whole(&run()), "hit", "{name}, warm");

        nvs_repo::unlink_dir(&link);
        nvs_repo::link_dir(&dir.join("releases").join("two"), &link);
        let moved = run();
        assert_eq!(moved.stdout, b"two", "{name}: the new code runs");
        assert!(why(&moved).starts_with("link:"), "{name}: {}", why(&moved));
        assert_eq!(whole(&run()), "hit", "{name}, warm again");
    }
}

/// A second `nvs build --compile` of the large program, unchanged, checks no file. It names
/// the entry `./app.nvs`, so it misses the program's manifest, as the warm run above does.
#[test]
fn a_warm_compiled_build_checks_no_file() {
    let (dir, files) = large_tree("build");
    let data = nvs_repo::scratch_private("warm-build");
    let args = |entry| ["build", "--compile", "--count", entry, "-o", "app-built"];
    let cold = passes(&dir, &data, &args("app.nvs"));
    assert_eq!(compiled(&cold, "checked"), files, "every file, cold");
    let warm = passes(&dir, &data, &args("./app.nvs"));
    assert_eq!(compiled(&warm, "checked"), 0, "no file, warm");
    assert_eq!(
        compiled(&warm, "records"),
        files,
        "one record per file, warm"
    );
    drop(fs::remove_dir_all(&dir));
}

/// After each kind of edit, an `nvs run` that starts from the records the last run wrote
/// reports what a run with an empty data folder reports: the same exit status, the same output
/// and the same diagnostics. Nothing but `nvs run` writes the warm records here.
#[test]
fn a_warm_run_reports_what_a_cold_one_does_after_every_kind_of_edit() {
    let run = |dir: &Path, data: &Path| {
        let out = nvs(dir, data, &["run", "app.nvs"]);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for parts in SIZES {
        let dir = tree("run-oracle", parts);
        let warm = nvs_repo::scratch_private("warm-run-oracle");
        run(&dir, &warm);
        for (kind, files) in edits(parts) {
            for (name, text) in &files {
                write(&dir, name, text);
            }
            let cold = nvs_repo::scratch_private("cold-run-oracle");
            assert_eq!(
                run(&dir, &cold),
                run(&dir, &warm),
                "nvs run after {kind}, at {parts} parts"
            );
        }
        drop(fs::remove_dir_all(&dir));
    }
}

/// `nvs serve app.nvs` in `dir` over `data`, killed when dropped.
struct Served {
    child: Child,
    lines: crossbeam_channel::Receiver<String>,
}

impl Served {
    fn start(dir: &Path, data: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(data)
            .args(["serve", "app.nvs", "--listen", "127.0.0.1:0"])
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let pipe = child.stderr.take().expect("standard error is piped");
        let (sent, lines) = crossbeam_channel::unbounded();
        thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if sent.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    /// The `program loaded` record of the server's start.
    fn loaded(&self) -> String {
        let started = Instant::now();
        let mut said = String::new();
        while let Some(left) = BOUND.checked_sub(started.elapsed()) {
            match self.lines.recv_timeout(left) {
                Ok(line) if line.contains("program loaded") => return line,
                Ok(line) => {
                    said.push_str(&line);
                    said.push('\n');
                }
                Err(_) => break,
            }
        }
        panic!("no `program loaded` record within {BOUND:?}: {said}")
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A server that starts over a tree and a data folder the last start compiled lowers and emits
/// no file: every file's code comes from the store, and no file is checked.
#[test]
fn a_server_start_on_an_unchanged_tree_lowers_and_emits_no_file() {
    for parts in SIZES {
        let dir = tree("serve", parts);
        let data = nvs_repo::scratch_private_for_socket("w", "run/serve-99999-1700000000000.new");
        let cold = Served::start(&dir, data.path()).loaded();
        assert_eq!(
            recorded(&cold, "lowered"),
            parts + 1,
            "every file, cold: {cold}"
        );
        let warm = Served::start(&dir, data.path()).loaded();
        for field in ["checked", "lowered", "emitted"] {
            assert_eq!(
                recorded(&warm, field),
                0,
                "{field} at {parts} parts: {warm}"
            );
        }
        drop(fs::remove_dir_all(&dir));
    }
}

/// An edit inside one method's body between two runs checks that one file: its signature did
/// not move, so no other file's recorded reads did.
#[test]
fn a_body_edit_between_two_runs_checks_one_file() {
    for parts in SIZES {
        let dir = tree("body", parts);
        let data = nvs_repo::scratch_private("warm-body");
        check(&dir, &data);
        write(&dir, "part5.nvs", &part(5, 50));
        let warm = check(&dir, &data);
        assert_eq!(
            compiled(&warm, "checked"),
            1,
            "the edited file, at {parts} parts"
        );
        drop(fs::remove_dir_all(&dir));
    }
}

/// After an edit inside one method's body, a run of the large program checks and lowers that
/// one file. The edit moves a read of the program's manifest, so the run takes the per-file
/// path, and every other file's record and lowered part come from the store.
#[test]
fn a_body_edit_checks_and_lowers_only_its_file() {
    let (dir, files) = large_tree("body-edit");
    let data = nvs_repo::scratch_private("warm-body-edit");
    passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let book = large::copied("Book.nvs", 3).replace("'book'", "'novel'");
    write(&dir.join("Shop3"), "Book.nvs", &book);
    let warm = passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let line = String::from_utf8_lossy(&warm.stderr);
    assert_eq!(compiled(&warm, "checked"), 1, "the edited file: {line}");
    assert_eq!(compiled(&warm, "lowered"), 1, "the edited file: {line}");
    assert_eq!(compiled(&warm, "records"), files - 1, "the others: {line}");
    assert_eq!(warm.stdout, b"ready\n", "the same output");
    drop(fs::remove_dir_all(&dir));
}

/// After an edit inside one method's body, a run of the large program decodes no file's
/// expression facts. The edited file is checked again, so its facts are new. Every other file
/// is linked from its lowered part in the store, so its facts stay encoded.
#[test]
fn an_unchanged_file_decodes_no_expression_table() {
    let (dir, files) = large_tree("facts");
    let data = nvs_repo::scratch_private("warm-facts");
    passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let book = large::copied("Book.nvs", 2).replace("'book'", "'novel'");
    write(&dir.join("Shop2"), "Book.nvs", &book);
    let warm = passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let line = String::from_utf8_lossy(&warm.stderr);
    assert_eq!(compiled(&warm, "records"), files - 1, "the others: {line}");
    assert_eq!(compiled(&warm, "lowered"), 1, "the edited file: {line}");
    assert_eq!(compiled(&warm, "facts"), 0, "no unchanged file: {line}");
    assert_eq!(warm.stdout, b"ready\n", "the same output");
    drop(fs::remove_dir_all(&dir));
}

/// A second `nvs check` of the large program, unchanged, lowers no file: its copy and form
/// warnings come from each file's stored check part, so no file's expression facts are decoded
/// either. After a body edit, the check lowers the edited file alone and links every other
/// file's part.
#[test]
fn a_warm_check_lowers_no_unchanged_file() {
    let (dir, files) = large_tree("check");
    let data = nvs_repo::scratch_private("warm-check-lowers");
    let cold = passes(&dir, &data, &["check", "--count", "app.nvs"]);
    let line = String::from_utf8_lossy(&cold.stderr);
    assert_eq!(
        compiled(&cold, "lowered"),
        files,
        "every file, cold: {line}"
    );
    let warm = passes(&dir, &data, &["check", "--count", "app.nvs"]);
    let line = String::from_utf8_lossy(&warm.stderr);
    assert_eq!(compiled(&warm, "checked"), 0, "no file checked: {line}");
    assert_eq!(compiled(&warm, "lowered"), 0, "no file lowered: {line}");
    assert_eq!(compiled(&warm, "facts"), 0, "no facts decoded: {line}");
    assert_eq!(warm.stdout, cold.stdout, "the same report");
    let report = |out: &Output| {
        String::from_utf8_lossy(&out.stderr)
            .lines()
            .filter(|line| !line.starts_with("compile: ") && !line.starts_with("phases: "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(report(&warm), report(&cold), "the same warnings");
    let book = large::copied("Book.nvs", 2).replace("'book'", "'novel'");
    write(&dir.join("Shop2"), "Book.nvs", &book);
    let edited = passes(&dir, &data, &["check", "--count", "app.nvs"]);
    let line = String::from_utf8_lossy(&edited.stderr);
    assert_eq!(compiled(&edited, "checked"), 1, "the edited file: {line}");
    assert_eq!(compiled(&edited, "lowered"), 1, "the edited file: {line}");
    let again = passes(&dir, &data, &["check", "--count", "app.nvs"]);
    assert_eq!(compiled(&again, "lowered"), 0, "stored after the edit");
    drop(fs::remove_dir_all(&dir));
}

/// After a new method in a class that other files of its copy extend, a run of the large
/// program checks the files that read the class's row, and no file of another copy.
#[test]
fn a_surface_edit_checks_only_the_files_that_read_it() {
    let (dir, files) = large_tree("surface-edit");
    let data = nvs_repo::scratch_private("warm-surface-edit");
    passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let product = large::copied("Product.nvs", 3).replace(
        "    abstract public function kind(): string;",
        "    public function weight(): int\n    {\n        return 1;\n    }\n\n    abstract public function kind(): string;",
    );
    write(&dir.join("Shop3"), "Product.nvs", &product);
    let warm = passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let line = String::from_utf8_lossy(&warm.stderr);
    let checked = compiled(&warm, "checked");
    let copy = large::files().len();
    assert!(
        (2..=copy).contains(&checked),
        "the edited file and its readers in its copy: {line}"
    );
    // Every file but the edited one has a record. A reader's reads moved, so its record is not
    // decoded: only the files kept from the store are.
    assert_eq!(compiled(&warm, "records"), files - checked, "{line}");
    assert_eq!(warm.stdout, b"ready\n", "the same output");
    drop(fs::remove_dir_all(&dir));
}

/// One kind of edit: a name, and the files it writes, each a name and its text.
type Edit = (&'static str, Vec<(String, String)>);

/// Every kind of edit the equivalence case applies to a tree of `parts` parts, in order, each
/// on the tree the one before it left.
fn edits(parts: usize) -> Vec<Edit> {
    let one = |name: &str, text: String| vec![(name.to_owned(), text)];
    vec![
        ("a body edit", one("part5.nvs", part(5, 50))),
        (
            "a signature edit",
            one(
                "part3.nvs",
                part(3, 3).replace("value(): int", "value(int $n = 0): int"),
            ),
        ),
        (
            "an edit that breaks a reader",
            one("part2.nvs", part(2, 2).replace("value(): int", "value(): string")),
        ),
        ("the fix of that edit", one("part2.nvs", part(2, 2))),
        (
            "a renamed class",
            one("part0.nvs", part(0, 0).replace("class Part0", "class First")),
        ),
        ("the rename undone", one("part0.nvs", part(0, 0))),
        (
            "a new file required",
            vec![
                (
                    "extra.nvs".to_owned(),
                    "<?nvs\nclass Extra {\n    public static function value(): int {\n        return 7;\n    }\n}\n"
                        .to_owned(),
                ),
                (
                    "app.nvs".to_owned(),
                    format!(
                        "<?nvs\nrequire './part{last}.nvs';\nrequire './extra.nvs';\n\necho Part{last}::value() + Extra::value(), \"\\n\";\n",
                        last = parts - 1
                    ),
                ),
            ],
        ),
        (
            "a required file removed",
            one(
                "app.nvs",
                format!(
                    "<?nvs\nrequire './part{last}.nvs';\n\necho Part{last}::value() + Extra::value(), \"\\n\";\n",
                    last = parts - 1
                ),
            ),
        ),
    ]
}

/// What a process reports for the tree: `nvs check --json`'s status and document, and `nvs run`'s
/// status and output.
fn report(dir: &Path, data: &Path) -> [(Option<i32>, Vec<u8>); 2] {
    let checked = nvs(dir, data, &["check", "--json", "app.nvs"]);
    let ran = nvs(dir, data, &["run", "app.nvs"]);
    [
        (checked.status.code(), checked.stdout),
        (ran.status.code(), ran.stdout),
    ]
}

/// After each kind of edit, a process that starts from the last one's records reports what a
/// process with an empty data folder reports: the same diagnostics and the same output.
#[test]
fn a_warm_start_reports_what_a_cold_one_does_after_every_kind_of_edit() {
    for parts in SIZES {
        let dir = tree("oracle", parts);
        let warm = nvs_repo::scratch_private("warm-oracle");
        report(&dir, &warm);
        for (kind, files) in edits(parts) {
            for (name, text) in &files {
                write(&dir, name, text);
            }
            let cold = nvs_repo::scratch_private("cold-oracle");
            let fresh = report(&dir, &cold);
            let kept = report(&dir, &warm);
            for ((fresh, kept), what) in fresh.iter().zip(&kept).zip(["nvs check", "nvs run"]) {
                assert_eq!(
                    (fresh.0, String::from_utf8_lossy(&fresh.1)),
                    (kept.0, String::from_utf8_lossy(&kept.1)),
                    "{what} after {kind}, at {parts} parts"
                );
            }
        }
        drop(fs::remove_dir_all(&dir));
    }
}

/// A file of the position case: an `extend` block of `Core\Time\Date` named `block`, which adds
/// `greet` after `gap` blank lines.
fn block_file(block: &str, gap: usize) -> String {
    format!(
        "<?nvs\nnamespace Shop;\n\nuse Core\\Time\\Date;\n\nextend Date as {block}\n{{\n{}    \
         public function greet(): string\n    {{\n        return \"{block}\";\n    }}\n}}\n",
        "\n".repeat(gap)
    )
}

/// Two blocks add `greet` to one type, so the check of `b.nvs` reports `E1011` with a label at
/// `a.nvs`'s `greet`. After an edit of `a.nvs` that moves only whitespace, which moves no row,
/// a process that starts from the last one's records puts that label where a cold one does.
#[test]
fn a_warm_check_points_into_another_file_where_a_cold_one_does() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join("position");
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    write(&dir, "a.nvs", &block_file("AlphaDays", 0));
    write(&dir, "b.nvs", &block_file("BetaDays", 0));
    write(
        &dir,
        "app.nvs",
        "<?nvs\nrequire './a.nvs';\nrequire './b.nvs';\n\necho \"ready\\n\";\n",
    );
    write(&dir, "nvs.toml", CONFIG);
    let warm = nvs_repo::scratch_private("warm-position");
    let json = |data: &Path| {
        let out = nvs(&dir, data, &["check", "--json", "app.nvs"]);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let first = json(&warm);
    assert!(first.1.contains("E1011"), "the blocks collide: {}", first.1);
    write(&dir, "a.nvs", &block_file("AlphaDays", 3));
    let cold = json(&nvs_repo::scratch_private("cold-position"));
    assert_ne!(first.1, cold.1, "the label moved with the edit");
    assert_eq!(json(&warm), cold, "the warm label is where the cold one is");
    drop(fs::remove_dir_all(&dir));
}

/// A class derives a codec and gets a property from a parent in another file, whose type has no
/// JSON form. The pass after the walk reports `E0756` with a label at the parent's property.
/// After an edit of the parent's file that moves only whitespace, a process that starts from the
/// last one's records puts that label where a cold one does.
#[test]
fn a_warm_check_points_at_an_inherited_codec_field_where_a_cold_one_does() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join("inherited-codec");
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    let parent = |gap: usize| {
        format!(
            "<?nvs\n{}class Plain {{}}\n\nclass Base {{\n    public Plain $item;\n}}\n",
            "\n".repeat(gap)
        )
    };
    write(&dir, "a.nvs", &parent(0));
    write(
        &dir,
        "b.nvs",
        "<?nvs\nrequire './a.nvs';\n\n#[Core\\Json\\Derive]\nclass Sub extends Base {\n}\n",
    );
    write(
        &dir,
        "app.nvs",
        "<?nvs\nrequire './b.nvs';\n\necho \"ready\\n\";\n",
    );
    write(&dir, "nvs.toml", CONFIG);
    let warm = nvs_repo::scratch_private("warm-inherited-codec");
    let json = |data: &Path| {
        let out = nvs(&dir, data, &["check", "--json", "app.nvs"]);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let first = json(&warm);
    assert!(
        first.1.contains("E0756"),
        "the property has no JSON form: {}",
        first.1
    );
    write(&dir, "a.nvs", &parent(3));
    let cold = json(&nvs_repo::scratch_private("cold-inherited-codec"));
    assert_ne!(first.1, cold.1, "the label moved with the edit");
    assert_eq!(json(&warm), cold, "the warm label is where the cold one is");
    drop(fs::remove_dir_all(&dir));
}

/// The name of the entry file is in the trace of a throw, and a stored part's key has only the
/// file's resolved path. A start that writes the entry another way, after an edit that leaves the
/// entry's key as it was, prints the trace a cold one does.
#[test]
fn a_warm_trace_names_the_entry_as_this_start_wrote_it() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join("entry-name");
    drop(fs::remove_dir_all(&dir));
    let sub = dir.join("sub");
    fs::create_dir_all(&sub).expect("the target's scratch directory is writable");
    let shop = |word: &str| {
        format!(
            "<?nvs\nclass Shop {{\n    public static function word(): string {{\n        return '{word}';\n    }}\n}}\n"
        )
    };
    write(&dir, "shop.nvs", &shop("one"));
    write(
        &dir,
        "app.nvs",
        "<?nvs\nrequire './shop.nvs';\n\nclass Cart {\n    public static function fail(): void {\n        throw new RuntimeError(Shop::word());\n    }\n}\n\nCart::fail();\n",
    );
    let warm = nvs_repo::scratch_private("warm-entry-name");
    let trace = |cwd: &Path, data: &Path, entry: &str| {
        let out = nvs(cwd, data, &["run", entry]);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let first = trace(&dir, &warm, "app.nvs");
    assert!(first.1.contains("app.nvs"), "{}", first.1);
    write(&dir, "shop.nvs", &shop("two"));
    let cold = trace(
        &sub,
        &nvs_repo::scratch_private("cold-entry-name"),
        "../app.nvs",
    );
    assert!(cold.1.contains("../app.nvs"), "{}", cold.1);
    assert_eq!(trace(&sub, &warm, "../app.nvs"), cold);
    drop(fs::remove_dir_all(&dir));
}

/// The `package.toml` of the grant cases: `Shop` and every namespace below it may read the
/// environment.
const GRANTED: &str = "[grants]\n'Shop\\*' = [\"env\"]\n";

/// Each edit of [`GRANTED`] the grant cases make, with its name: the grant taken away, and a
/// `[[restrict]]` entry that allows `Core\Str::upper` only in a namespace the program does not
/// have.
const GRANT_EDITS: [(&str, &str); 2] = [
    ("a removed grant", "[grants]\n'Shop\\*' = []\n"),
    (
        "a new restriction",
        "[grants]\n'Shop\\*' = [\"env\"]\n\n[[restrict]]\nuse = 'Core\\Str::upper'\nallow = ['Nowhere\\*']\n",
    ),
];

/// A tree whose `Shop\Cart::may` returns whether its namespace may read the environment, under
/// [`GRANTED`]: the program `app.nvs` prints that and an upper-case word, and `app_test.nvs` tests
/// both. In a fresh directory named for `case`.
fn shop_tree(case: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join(case);
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    write(
        &dir,
        "shop.nvs",
        "<?nvs\nnamespace Shop;\n\nclass Cart {\n    public static function may(): bool {\n        return Core\\Cap::has('env');\n    }\n}\n",
    );
    write(
        &dir,
        "app.nvs",
        "<?nvs\nrequire './shop.nvs';\n\necho Shop\\Cart::may() ? 'true' : 'false', \"\\n\";\necho Core\\Str::upper('ok'), \"\\n\";\n",
    );
    write(
        &dir,
        "app_test.nvs",
        "<?nvs\nrequire './shop.nvs';\n\nuse Core\\Test;\n\nfinal class CartTest {\n    #[Test]\n    public function readsTheEnvironment(): void {\n        Test::assertSame(Shop\\Cart::may(), true);\n        Test::assertSame(Core\\Str::upper('ok'), 'OK');\n    }\n}\n",
    );
    write(&dir, "package.toml", GRANTED);
    write(&dir, "nvs.toml", CONFIG);
    dir
}

/// What one start reported: its exit status, and its output and diagnostics with every timing
/// left out, since `nvs test` prints how long each test took.
fn outcome(out: &Output) -> (Option<i32>, String) {
    let timed = |word: &str| {
        word.strip_suffix("ms")
            .is_some_and(|number| number.is_empty() || number.parse::<f64>().is_ok())
            || word.parse::<f64>().is_ok()
    };
    let text = [&out.stdout, &out.stderr]
        .iter()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .collect::<String>()
        .lines()
        .map(|line| {
            line.split_whitespace()
                .filter(|word| !timed(word))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    (out.status.code(), text)
}

/// After a grant is taken away, or a `[[restrict]]` entry is added, an `nvs check`, `nvs run` or
/// `nvs test` that starts from the records and the manifest the last two starts wrote reports
/// what a start with an empty data folder reports. The grants and the restrictions are in every
/// key a start reads, so the store holds no result made under the old table.
#[test]
fn a_grant_or_restriction_edit_reaches_a_warm_start() {
    let commands: [&[&str]; 3] = [
        &["check", "app.nvs"],
        &["run", "app.nvs"],
        &["test", "app_test.nvs"],
    ];
    for (at, (kind, edited)) in GRANT_EDITS.iter().enumerate() {
        for args in commands {
            let dir = shop_tree(&format!("grants-{at}-{}", args[0]));
            let warm = nvs_repo::scratch_private("warm-grants");
            // Twice, so the second start takes what the first one wrote.
            nvs(&dir, &warm, args);
            let before = outcome(&nvs(&dir, &warm, args));
            write(&dir, "package.toml", edited);
            let cold = nvs_repo::scratch_private("cold-grants");
            let fresh = outcome(&nvs(&dir, &cold, args));
            // `Core\Cap::has` compiles under any grant, so `nvs check` reports no change for a
            // removed grant. Every other start reports one.
            if at > 0 || args[0] != "check" {
                assert_ne!(
                    fresh, before,
                    "`nvs {}` after {kind} reports something new",
                    args[0]
                );
            }
            assert_eq!(
                outcome(&nvs(&dir, &warm, args)),
                fresh,
                "a warm `nvs {}` after {kind}",
                args[0]
            );
            drop(fs::remove_dir_all(&dir));
        }
    }
}

/// A `package.toml` whose `[[restrict]]` entry allows `Core\Str::upper` only in a namespace the
/// program does not have, with `gap` spaces after the `use` key, so the entry stays on line 2.
fn moved_restriction(gap: usize) -> String {
    format!(
        "[[restrict]]\nuse{} = 'Core\\Str::upper'\nallow = ['Nowhere\\*']\n",
        " ".repeat(gap)
    )
}

/// The check of `shop.nvs` reports `E0664` with the label "the restriction" at the entry's `use`
/// in `package.toml`. After an edit that moves the entry within its line, a check that starts from
/// the last one's records puts that label where a check with an empty data folder does. The
/// restrictions' digest covers the entry's offsets, and the editor's kept check is held to the
/// same in `nvs-lsp`'s `a_restriction_moved_within_its_line_is_published_where_it_is`.
#[test]
fn a_warm_check_points_into_a_moved_restriction_where_a_cold_one_does() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join("restriction-position");
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    write(
        &dir,
        "shop.nvs",
        "<?nvs\nnamespace Shop;\n\nclass Cart {\n    public static function name(): string {\n        return Core\\Str::upper('cart');\n    }\n}\n",
    );
    write(
        &dir,
        "app.nvs",
        "<?nvs\nrequire './shop.nvs';\n\necho Shop\\Cart::name(), \"\\n\";\n",
    );
    write(&dir, "package.toml", &moved_restriction(0));
    write(&dir, "nvs.toml", CONFIG);
    let warm = nvs_repo::scratch_private("warm-restriction");
    let json = |data: &Path| {
        let out = nvs(&dir, data, &["check", "--json", "app.nvs"]);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let first = json(&warm);
    assert!(
        first.1.contains("E0664"),
        "the use is restricted: {}",
        first.1
    );
    write(&dir, "package.toml", &moved_restriction(4));
    let cold = json(&nvs_repo::scratch_private("cold-restriction"));
    assert_ne!(first.1, cold.1, "the label moved with the edit");
    assert_eq!(json(&warm), cold, "the warm label is where the cold one is");
    drop(fs::remove_dir_all(&dir));
}

/// Each `package.toml` the grant-pass cases write in turn, on one data folder: the grant taken
/// away, given back, `Shop\Reader` alone held to an empty line, and a line for a namespace the
/// program does not have. The grants are in no record's key, so each warm start reads the
/// records the one before it wrote.
const GRANT_STEPS: [(&str, &str); 4] = [
    ("a removed grant", "[grants]\n'Shop\\*' = []\n"),
    ("a grant given back", GRANTED),
    (
        "a narrower line",
        "[grants]\n'Shop\\*' = [\"env\"]\n'Shop\\Reader' = []\n",
    ),
    (
        "a line for another namespace",
        "[grants]\n'Shop\\*' = [\"env\"]\n'Blog\\*' = []\n",
    ),
];

/// [`shop_tree`] with `Shop\Reader\Home`, which reads the environment, so a start under a line
/// that does not grant `env` to `Shop\Reader` reports `E0658`.
fn reader_tree(case: &str) -> PathBuf {
    let dir = shop_tree(case);
    write(
        &dir,
        "reader.nvs",
        "<?nvs\nnamespace Shop\\Reader;\n\nfinal class Home {\n    public static function known(): bool {\n        return Core\\Env::get('HOME') != null;\n    }\n}\n",
    );
    write(
        &dir,
        "app.nvs",
        "<?nvs\nrequire './shop.nvs';\nrequire './reader.nvs';\n\necho Shop\\Cart::may() ? 'true' : 'false', \"\\n\";\necho Core\\Str::upper('ok'), \"\\n\";\n",
    );
    write(
        &dir,
        "app_test.nvs",
        "<?nvs\nrequire './shop.nvs';\nrequire './reader.nvs';\n\nuse Core\\Test;\n\nfinal class CartTest {\n    #[Test]\n    public function readsTheEnvironment(): void {\n        Test::assertSame(Shop\\Cart::may(), true);\n    }\n}\n",
    );
    dir
}

/// After each edit of [`GRANT_STEPS`], an `nvs check`, `nvs run` or `nvs test` that starts
/// from the records the starts before it wrote reports what a start with an empty data folder
/// reports, `E0658` included: the grant pass decides every site of every file on every start.
#[test]
fn after_a_grant_edit_a_warm_start_reports_what_a_cold_one_does() {
    let commands: [&[&str]; 3] = [
        &["check", "app.nvs"],
        &["run", "app.nvs"],
        &["test", "app_test.nvs"],
    ];
    for args in commands {
        let dir = reader_tree(&format!("grant-pass-{}", args[0]));
        let warm = nvs_repo::scratch_private("warm-grant-pass");
        nvs(&dir, &warm, args);
        for (kind, edited) in GRANT_STEPS {
            write(&dir, "package.toml", edited);
            let cold = nvs_repo::scratch_private("cold-grant-pass");
            let fresh = outcome(&nvs(&dir, &cold, args));
            if kind == "a removed grant" || kind == "a narrower line" {
                assert!(
                    fresh.1.contains("E0658"),
                    "`nvs {}` after {kind} reports E0658: {}",
                    args[0],
                    fresh.1
                );
            }
            assert_eq!(
                outcome(&nvs(&dir, &warm, args)),
                fresh,
                "a warm `nvs {}` after {kind}",
                args[0]
            );
        }
        drop(fs::remove_dir_all(&dir));
    }
}

/// `Core\Cap::has` returns what the namespace's line grants now, in a warm run as in a cold
/// one, as the grant is taken away and given back. No edit checks a file again. A line no
/// namespace of the program matches lowers no file, and a removed grant lowers only the file
/// under it.
#[test]
fn after_a_grant_edit_a_warm_run_answers_cap_has_as_a_cold_one_does() {
    let dir = shop_tree("grant-pass-cap-has");
    let warm = nvs_repo::scratch_private("warm-cap-has");
    let run = ["run", "--count", "app.nvs"];
    let first = passes(&dir, &warm, &run);
    assert!(String::from_utf8_lossy(&first.stdout).starts_with("true\n"));
    // `app.nvs` and `shop.nvs` are lowered against each other, so the last edit, back to the
    // first table, may find `app.nvs`'s part lowered against the other `shop.nvs`. It is not
    // counted.
    for (edited, says, lowered) in [
        (
            "[grants]\n'Shop\\*' = [\"env\"]\n'Blog\\*' = []\n",
            "true\n",
            Some(0),
        ),
        ("[grants]\n'Shop\\*' = []\n", "false\n", Some(1)),
        (GRANTED, "true\n", None),
    ] {
        write(&dir, "package.toml", edited);
        let kept = passes(&dir, &warm, &run);
        let cold = nvs_repo::scratch_private("cold-cap-has");
        let fresh = passes(&dir, &cold, &run);
        assert!(String::from_utf8_lossy(&fresh.stdout).starts_with(says));
        assert_eq!(kept.stdout, fresh.stdout, "under {edited}");
        assert_eq!(compiled(&kept, "checked"), 0, "under {edited}");
        if let Some(lowered) = lowered {
            assert_eq!(compiled(&kept, "lowered"), lowered, "under {edited}");
        }
    }
    drop(fs::remove_dir_all(&dir));
}

/// A tree whose package `Shop\Disk` lists `env` as optional: `Store::force` reads the
/// environment, and the entry prints whether that throws. `line` is the package's grant line.
fn optional_tree(case: &str, line: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join(case);
    drop(fs::remove_dir_all(&dir));
    let src = dir.join("vendor").join("shop").join("disk").join("src");
    fs::create_dir_all(&src).expect("the target's scratch directory is writable");
    write(
        &src,
        "Store.nvs",
        "<?nvs\nnamespace Shop\\Disk;\n\nfinal class Store\n{\n    public static function force(): string\n    {\n        Core\\Env::get('HOME');\n        return \"reached\";\n    }\n}\n",
    );
    write(
        &dir.join("vendor").join("shop").join("disk"),
        "package.toml",
        "[package]\nname = 'Shop\\Disk'\n\n[capabilities]\nrequired = []\noptional = [\"env\"]\n",
    );
    write(
        &dir,
        "app.nvs",
        "<?nvs\nautoload('./vendor/shop/disk/src', {prefix: 'Shop\\Disk', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\ntry {\n    echo Shop\\Disk\\Store::force(), \"\\n\";\n} catch (RuntimeError $e) {\n    echo \"thrown\\n\";\n}\n",
    );
    write(&dir, "package.toml", line);
    write(&dir, "nvs.toml", CONFIG);
    dir
}

/// A capability its package lists as `optional` throws where the line does not grant it, after
/// a grant edit, in a warm run as after a cold start: the guard is the grant pass's, and the
/// lowered part of the file it is in is keyed on the line.
#[test]
fn after_a_grant_edit_an_optional_capability_throws_as_after_a_cold_start() {
    let granted = "[grants]\n'Shop\\Disk\\*' = [\"env\"]\n";
    let dir = optional_tree("grant-pass-optional", granted);
    let warm = nvs_repo::scratch_private("warm-optional");
    let run = ["run", "app.nvs"];
    let first = passes(&dir, &warm, &run);
    assert_eq!(String::from_utf8_lossy(&first.stdout), "reached\n");
    for (edited, says) in [
        ("[grants]\n'Shop\\Disk\\*' = []\n", "thrown\n"),
        (granted, "reached\n"),
    ] {
        write(&dir, "package.toml", edited);
        let cold = nvs_repo::scratch_private("cold-optional");
        let fresh = passes(&dir, &cold, &run);
        assert_eq!(
            String::from_utf8_lossy(&fresh.stdout),
            says,
            "under {edited}"
        );
        let kept = passes(&dir, &warm, &run);
        assert_eq!(kept.stdout, fresh.stdout, "a warm run under {edited}");
    }
    drop(fs::remove_dir_all(&dir));
}

/// A `[grants]` edit checks no file again: a check record names no grant, and the grant pass
/// decides each site from the records on every start.
#[test]
fn a_grant_edit_checks_no_file_again() {
    // A check that reports an error prints no count, so the tree reads no environment.
    let dir = shop_tree("grant-pass-checks");
    let data = nvs_repo::scratch_private("grant-pass-checks");
    let first = nvs(&dir, &data, &["check", "--count", "app.nvs"]);
    assert!(compiled(&first, "checked") > 0);
    for (kind, edited) in GRANT_STEPS {
        write(&dir, "package.toml", edited);
        let out = nvs(&dir, &data, &["check", "--count", "app.nvs"]);
        assert_eq!(compiled(&out, "checked"), 0, "after {kind}");
    }
    drop(fs::remove_dir_all(&dir));
}

/// The program of the operator cases: the parts of [`tree`], and an entry that opens a database
/// on a host written as a literal. `call` says whether the entry calls the open, which a host
/// the configuration grants must not, since this test reaches no database.
fn operator_tree(case: &str, call: bool) -> PathBuf {
    let dir = tree(case, SIZES[0]);
    let last = SIZES[0] - 1;
    let reach = if call {
        "try {\n    Remote::reach();\n} catch (RuntimeError $refused) {\n    echo $refused->message, \"\\n\";\n}\n"
    } else {
        ""
    };
    write(
        &dir,
        "app.nvs",
        &format!(
            "<?nvs\nrequire './part{last}.nvs';\n\nfinal class Remote {{\n    public static function reach(): void {{\n        Core\\Db::open({{\n            driver: Core\\Db\\Driver::Postgres,\n            host: \"db.example.test\",\n            database: \"shop\",\n            user: \"app\",\n            password: \"hunter2\",\n        }});\n    }}\n}}\n\n{reach}echo Part{last}::value(), \"\\n\";\n"
        ),
    );
    dir
}

/// The `nvs.toml` of the operator cases: [`CONFIG`] and `extra`.
fn config_with(extra: &str) -> String {
    format!("{CONFIG}\n{extra}")
}

/// `nvs check` reports a host the operator's `[capabilities.db]` does not grant, and `nvs run`
/// of the same program starts from the records the check wrote and leaves the host to the door,
/// where the program catches the denial. A check after the run reports the host again. A check
/// that reports an error prints no count, so the run's count is the proof the two share records.
#[test]
fn nvs_run_leaves_the_operators_capabilities_to_the_door_and_nvs_check_reports_them() {
    let dir = operator_tree("operator-door", true);
    write(
        &dir,
        "nvs.toml",
        &config_with("[capabilities.db]\nopen = [\"127.0.0.1\"]\n"),
    );
    let data = nvs_repo::scratch_private("operator-door");
    let refused = "`db.example.test` is not a host this deployment's `db.open` grants";
    let first = nvs(&dir, &data, &["check", "--count", "app.nvs"]);
    assert_ne!(first.status.code(), Some(0), "the check reports the host");
    assert!(String::from_utf8_lossy(&first.stderr).contains(refused));
    let run = passes(&dir, &data, &["run", "--count", "app.nvs"]);
    let printed = String::from_utf8_lossy(&run.stdout);
    assert!(
        printed.starts_with("Core\\Db::open needs the capability `db.open` for db.example.test"),
        "the run catches the denial: {printed}"
    );
    assert_eq!(
        compiled(&run, "checked"),
        0,
        "the run reads the check's records"
    );
    let again = nvs(&dir, &data, &["check", "--count", "app.nvs"]);
    assert_eq!(outcome(&again).0, outcome(&first).0);
    assert!(String::from_utf8_lossy(&again.stderr).contains(refused));
    drop(fs::remove_dir_all(&dir));
}

/// Under every `[capabilities]` block, `nvs check` and `nvs run` read each other's records: an
/// edit to the block checks no file again, and a warm check reports what a cold one does. A
/// check that reports an error prints no count, so only a passing check's count is read.
#[test]
fn a_check_and_a_run_share_records_under_any_capabilities_block() {
    let dir = operator_tree("operator-share", false);
    let warm = nvs_repo::scratch_private("operator-share");
    let blocks = [
        "",
        "[capabilities.db]\nopen = [\"127.0.0.1\"]\n",
        "[capabilities.db]\nopen = [\"db.example.test\"]\n",
        "",
    ];
    for (step, block) in blocks.into_iter().enumerate() {
        write(&dir, "nvs.toml", &config_with(block));
        let cold = nvs_repo::scratch_private("operator-share-cold");
        let fresh = nvs(&dir, &cold, &["check", "--count", "app.nvs"]);
        let kept = nvs(&dir, &warm, &["check", "--count", "app.nvs"]);
        assert_eq!(
            outcome(&kept).0,
            outcome(&fresh).0,
            "a warm check under {block:?}"
        );
        let says = |out: &Output| String::from_utf8_lossy(&out.stderr).contains("db.example.test");
        assert_eq!(says(&kept), says(&fresh), "a warm check under {block:?}");
        if step > 0 && kept.status.code() == Some(0) {
            assert_eq!(compiled(&kept, "checked"), 0, "a check under {block:?}");
        }
        let run = passes(&dir, &warm, &["run", "--count", "app.nvs"]);
        assert_eq!(compiled(&run, "checked"), 0, "a run under {block:?}");
    }
    drop(fs::remove_dir_all(&dir));
}

/// After an edit to `[regex] backtracking`, a warm check reports what a cold one does and checks
/// no file: the pattern's verdict is a pass over the records, and neither a record nor the
/// store's environment names the policy.
#[test]
fn after_a_backtracking_edit_a_warm_check_reports_what_a_cold_one_does() {
    let dir = tree("operator-backtracking", SIZES[0]);
    let last = SIZES[0] - 1;
    write(
        &dir,
        "app.nvs",
        &format!(
            "<?nvs\nrequire './part{last}.nvs';\n\nCore\\Regex\\Pattern $atomic = Core\\Regex::compile(\"(?=x|(x))\\\\1x\");\necho Part{last}::value(), \"\\n\";\n"
        ),
    );
    let warm = nvs_repo::scratch_private("operator-backtracking");
    let first = nvs(&dir, &warm, &["check", "--count", "app.nvs"]);
    assert!(compiled(&first, "checked") > 0);
    for policy in ["warn", "deny", "allow", "deny"] {
        write(
            &dir,
            "nvs.toml",
            &config_with(&format!("[regex]\nbacktracking = \"{policy}\"\n")),
        );
        let cold = nvs_repo::scratch_private("operator-backtracking-cold");
        let fresh = nvs(&dir, &cold, &["check", "--count", "app.nvs"]);
        let kept = nvs(&dir, &warm, &["check", "--count", "app.nvs"]);
        let reported = |out: &Output| {
            String::from_utf8_lossy(&out.stderr).contains("backtracking regex engine")
        };
        assert_eq!(
            reported(&fresh),
            policy != "allow",
            "a cold check under {policy}"
        );
        assert_eq!(
            reported(&kept),
            reported(&fresh),
            "a warm check under {policy}"
        );
        assert_eq!(
            outcome(&kept).0,
            outcome(&fresh).0,
            "a warm check under {policy}"
        );
        // A check that stops on an error prints no count line, so the count is read where it passes.
        if kept.status.code() == Some(0) {
            assert_eq!(compiled(&kept, "checked"), 0, "a warm check under {policy}");
        }
    }
    drop(fs::remove_dir_all(&dir));
}

/// The size of the store's header, which the record's payload follows: magic, format version,
/// environment hash, payload length and checksum.
const HEADER: usize = 4 + 2 + 32 + 8 + 32;

/// Every file under `dir` whose payload is a source file's record. A lowered part has the same
/// shape and magic with no reads, so a payload whose read count is zero is a part, not a record.
fn records(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.map_while(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            records(&path, found);
        } else if fs::read(&path).is_ok_and(|bytes| {
            bytes.get(HEADER..HEADER + 4) == Some(&b"NVSR"[..])
                && bytes
                    .get(HEADER + 4..HEADER + 8)
                    .is_some_and(|reads| reads != [0; 4])
        }) {
            found.push(path);
        }
    }
}

/// A record whose checksum fails, and one whose header names another environment, are misses:
/// the file is checked as a cold process checks it, and the report is the cold one's.
#[test]
fn a_damaged_or_foreign_record_is_a_miss() {
    let parts = SIZES[0];
    let dir = tree("damaged", parts);
    let data = nvs_repo::scratch_private("warm-damaged");
    let cold = check(&dir, &data);
    let mut found = Vec::new();
    records(&data.join("cache"), &mut found);
    assert_eq!(found.len(), parts + 1, "one record per file: {found:?}");
    for (n, path) in found.iter().enumerate() {
        let mut bytes = fs::read(path).expect("the record is read");
        // An even record's payload is damaged, so its checksum fails. An odd record's
        // environment hash is changed, so it names another environment.
        let at = if n % 2 == 0 { bytes.len() - 1 } else { 6 };
        bytes[at] ^= 0xff;
        fs::write(path, bytes).expect("the record is written back");
    }
    let warm = check(&dir, &data);
    assert_eq!(
        compiled(&warm, "checked"),
        parts + 1,
        "every record is a miss"
    );
    assert_eq!(warm.stdout, cold.stdout, "the same report");
    drop(fs::remove_dir_all(&dir));
}

/// How many times each file of a store was written, counted between the commands of a case. A
/// file that is new, or whose modification time moved, was written once more.
#[derive(Default)]
struct Writes {
    seen: BTreeMap<PathBuf, SystemTime>,
    count: BTreeMap<PathBuf, usize>,
}

impl Writes {
    /// Counts each file under `dir` written since the last call.
    fn take(&mut self, dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.map_while(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                self.take(&path);
                continue;
            }
            let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) else {
                continue;
            };
            if self.seen.insert(path.clone(), modified) != Some(modified) {
                *self.count.entry(path).or_default() += 1;
            }
        }
    }

    /// Each file written more than once since the counts were cleared, with its payload's magic
    /// and its count, and the counts cleared.
    fn twice(&mut self) -> Vec<String> {
        let twice = self
            .count
            .iter()
            .filter(|(_, count)| **count > 1)
            .map(|(path, count)| {
                let magic = fs::read(path)
                    .ok()
                    .and_then(|bytes| bytes.get(HEADER..HEADER + 4).map(<[u8]>::to_vec))
                    .unwrap_or_default();
                format!("{} {count}x", String::from_utf8_lossy(&magic))
            })
            .collect();
        self.count.clear();
        twice
    }
}

/// The library `lib.nvs` and the two programs `blog.nvs` and `shop.nvs` that load it. The
/// library calls `Site::name`, and each program declares `Site` with another signature, so the
/// library's check reads another row in each program.
fn shared_library_tree(case: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join(case);
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    write(
        &dir,
        "lib.nvs",
        "<?nvs\nclass Lib {\n    public static function show(): string {\n        return Site::name();\n    }\n}\n",
    );
    for (name, params) in [("blog", ""), ("shop", "int $n = 0")] {
        write(
            &dir,
            &format!("{name}.nvs"),
            &format!(
                "<?nvs\nrequire './lib.nvs';\n\nclass Site {{\n    public static function name({params}): string {{\n        return \"{name}\";\n    }}\n}}\n\necho Lib::show(), \"\\n\";\n"
            ),
        );
    }
    write(&dir, "nvs.toml", CONFIG);
    dir
}

/// Two programs that share a library read other rows through it, so the library has a record
/// for each. Checking the two in turn keeps both: once each was checked, a check of either
/// checks no file and writes no record.
#[test]
fn two_programs_that_share_a_library_each_keep_its_record() {
    let dir = shared_library_tree("two-programs");
    let data = nvs_repo::scratch_private("warm-two-programs");
    let check = |program: &str| {
        let out = nvs(&dir, &data, &["check", "--count", program]);
        let line = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(0), "{line}");
        (compiled(&out, "checked"), compiled(&out, "records"), line)
    };
    let (checked, _, line) = check("blog.nvs");
    assert_eq!(checked, 2, "both files, cold: {line}");
    let (checked, _, line) = check("shop.nvs");
    assert_eq!(checked, 2, "the library reads another row: {line}");
    for _ in 0..2 {
        for program in ["blog.nvs", "shop.nvs"] {
            let (checked, records, line) = check(program);
            assert_eq!(checked, 0, "{program} checks no file: {line}");
            assert_eq!(records, 2, "{program} reads both records: {line}");
        }
    }
    let mut found = Vec::new();
    records(&data.join("cache"), &mut found);
    assert_eq!(
        found.len(),
        4,
        "one record per program and two of the library: {found:?}"
    );
    drop(fs::remove_dir_all(&dir));
}

/// A library and the two programs `blog.nvs` and `shop.nvs` that require it, in a fresh
/// directory named for `case`. Each program's text follows its `require` line.
fn library_tree(case: &str, library: &str, blog: &str, shop: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join(case);
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    write(&dir, "lib.nvs", &format!("<?nvs\n{library}"));
    for (name, body) in [("blog.nvs", blog), ("shop.nvs", shop)] {
        write(
            &dir,
            name,
            &format!("<?nvs\nrequire './lib.nvs';\n\n{body}"),
        );
    }
    write(&dir, "nvs.toml", CONFIG);
    dir
}

/// What `nvs run program` printed in `dir` with `data`, which must pass.
fn ran(dir: &Path, data: &Path, program: &str) -> String {
    let out = nvs(dir, data, &["run", program]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{program}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

/// Runs `blog.nvs` and then `shop.nvs` on one data folder, twice, and checks that each prints
/// what it prints alone. The library's record from one program is never the other's.
fn each_program_prints_its_own(case: &str, library: &str, programs: [(&str, &str); 2]) {
    each_program_prints_its_own_with(case, library, programs, &[]);
}

/// [`each_program_prints_its_own`] in a tree that has `files` too, each a name and its text.
fn each_program_prints_its_own_with(
    case: &str,
    library: &str,
    programs: [(&str, &str); 2],
    files: &[(&str, &str)],
) {
    let [(blog, blog_prints), (shop, shop_prints)] = programs;
    let dir = library_tree(case, library, blog, shop);
    for (name, text) in files {
        write(&dir, name, text);
    }
    let data = nvs_repo::scratch_private(&format!("warm-{case}"));
    for _ in 0..2 {
        assert_eq!(ran(&dir, &data, "blog.nvs"), blog_prints, "blog.nvs");
        assert_eq!(ran(&dir, &data, "shop.nvs"), shop_prints, "shop.nvs");
    }
    drop(fs::remove_dir_all(&dir));
}

/// The library of the cases below: `Config::name` calls `label`, which `BlogConfig` overrides.
const CONFIG_LIBRARY: &str = "abstract class Config {\n    public function name(): string {\n        return $this->label();\n    }\n\n    public function label(): string {\n        return \"base\";\n    }\n}\n\nclass BlogConfig extends Config {\n    public function label(): string {\n        return \"blog\";\n    }\n}\n";

/// A method call in a library is direct where one body answers it. A second program that adds
/// a subclass with its own body reads the library's record of the first program's graph only
/// if that record read the classes below `Config`, and it does: the call runs `ShopConfig`'s
/// body.
#[test]
fn a_subclass_another_program_adds_runs_its_own_method() {
    each_program_prints_its_own(
        "subclass-of-another-program",
        CONFIG_LIBRARY,
        [
            ("echo (new BlogConfig())->name(), \"\\n\";\n", "blog\n"),
            (
                "class ShopConfig extends Config {\n    public function label(): string {\n        return \"shop\";\n    }\n}\n\necho (new ShopConfig())->name(), \"\\n\";\n",
                "shop\n",
            ),
        ],
    );
}

/// The same call when the body it runs is a property read: the second program's subclass has
/// other properties, so a direct call of `BlogConfig::label` would read the wrong slot. The run
/// calls `ShopConfig`'s own method and passes.
#[test]
fn a_subclass_with_other_properties_runs_its_own_method() {
    let library = CONFIG_LIBRARY.replace(
        "class BlogConfig extends Config {\n    public function label(): string {\n        return \"blog\";\n    }\n}\n",
        "class BlogConfig extends Config {\n    public string $tag = \"blog\";\n\n    public function label(): string {\n        return $this->tag;\n    }\n}\n",
    );
    each_program_prints_its_own(
        "subclass-with-other-properties",
        &library,
        [
            ("echo (new BlogConfig())->name(), \"\\n\";\n", "blog\n"),
            (
                "class ShopConfig extends Config {\n    public int $count = 123456789;\n\n    public function label(): string {\n        return \"shop\";\n    }\n}\n\necho (new ShopConfig())->name(), \"\\n\";\n",
                "shop\n",
            ),
        ],
    );
}

/// `static::LABEL` is read as its value where no class below declares it again. A second program
/// whose subclass declares it again reads its own value.
#[test]
fn a_constant_another_program_declares_again_is_read_from_its_class() {
    each_program_prints_its_own(
        "constant-declared-again",
        "abstract class Config {\n    public const string LABEL = \"base\";\n\n    public function name(): string {\n        return static::LABEL;\n    }\n}\n\nclass BlogConfig extends Config {\n}\n",
        [
            ("echo (new BlogConfig())->name(), \"\\n\";\n", "base\n"),
            (
                "class ShopConfig extends Config {\n    public const string LABEL = \"shop\";\n}\n\necho (new ShopConfig())->name(), \"\\n\";\n",
                "shop\n",
            ),
        ],
    );
}

/// `Core\Program::classes<Plugin>()` in the library lists the classes of the program that runs.
#[test]
fn a_class_query_in_a_library_lists_the_classes_of_the_program_that_runs() {
    each_program_prints_its_own(
        "class-query-in-a-library",
        "interface Plugin {\n    public function title(): string;\n}\n\nclass BlogPlugin implements Plugin {\n    public function title(): string {\n        return \"blog\";\n    }\n}\n\nclass Lister {\n    public static function show(): void {\n        foreach (Core\\Program::classes<Plugin>() as var $class) {\n            echo $class->name, \"\\n\";\n        }\n    }\n}\n",
        [
            ("Lister::show();\n", "BlogPlugin\n"),
            (
                "class ShopPlugin implements Plugin {\n    public function title(): string {\n        return \"shop\";\n    }\n}\n\nLister::show();\n",
                "BlogPlugin\nShopPlugin\n",
            ),
        ],
    );
}

/// One program whose edit adds a subclass with its own body: the next run calls that body.
#[test]
fn a_subclass_an_edit_adds_runs_its_own_method() {
    let dir = library_tree(
        "subclass-an-edit-adds",
        CONFIG_LIBRARY,
        "echo (new BlogConfig())->name(), \"\\n\";\n",
        "",
    );
    let data = nvs_repo::scratch_private("warm-subclass-an-edit-adds");
    assert_eq!(ran(&dir, &data, "blog.nvs"), "blog\n");
    write(
        &dir,
        "blog.nvs",
        "<?nvs\nrequire './lib.nvs';\n\nclass ShopConfig extends Config {\n    public function label(): string {\n        return \"shop\";\n    }\n}\n\necho (new ShopConfig())->name(), \"\\n\";\n",
    );
    assert_eq!(ran(&dir, &data, "blog.nvs"), "shop\n");
    drop(fs::remove_dir_all(&dir));
}

/// The library of the restriction cases: `Caller::call` calls `open` through `mixed`, and prints
/// `refused` where a `[[restrict]]` entry does not allow the call there.
const CALLER_LIBRARY: &str = "class Caller {\n    public static function call(mixed $box): void {\n        try {\n            echo $box->open(), \"\\n\";\n        } catch (LogicError $error) {\n            echo \"refused\\n\";\n        }\n    }\n}\n";

/// A class in the namespace `Secret`, named `name`, with an `open` method, and the class
/// `Factory\{name}Maker` that makes one.
fn secret_class(name: &str) -> String {
    format!(
        "<?nvs\nnamespace Secret;\n\nfinal class {name} {{\n    public function open(): string {{\n        return \"open\";\n    }}\n}}\n"
    )
}

/// The class `Factory\{name}Maker`, whose `make` returns a new `Secret\{name}`.
fn secret_maker(name: &str) -> String {
    format!(
        "<?nvs\nnamespace Factory;\n\nuse Secret\\{name};\n\nfinal class {name}Maker {{\n    public static function make(): mixed {{\n        return new {name}();\n    }}\n}}\n"
    )
}

/// A call through `mixed` in a library is refused on every class of a restricted namespace. A
/// second program that has the first program's class and one more in that namespace is refused
/// on the one more too.
#[test]
fn a_restricted_class_another_program_adds_is_refused_through_mixed() {
    let (vault, vault_maker) = (secret_class("Vault"), secret_maker("Vault"));
    let (safe, safe_maker) = (secret_class("Safe"), secret_maker("Safe"));
    each_program_prints_its_own_with(
        "restricted-class-of-another-program",
        CALLER_LIBRARY,
        [
            (
                "require './vault.nvs';\nrequire './vault_maker.nvs';\n\nCaller::call(Factory\\VaultMaker::make());\n",
                "refused\n",
            ),
            (
                "require './vault.nvs';\nrequire './safe.nvs';\nrequire './safe_maker.nvs';\n\nCaller::call(Factory\\SafeMaker::make());\n",
                "refused\n",
            ),
        ],
        &[
            ("vault.nvs", &vault),
            ("vault_maker.nvs", &vault_maker),
            ("safe.nvs", &safe),
            ("safe_maker.nvs", &safe_maker),
            (
                "package.toml",
                "[[restrict]]\nuse = 'Secret'\nallow = ['Factory']\n",
            ),
        ],
    );
}

/// A restricted method is restricted on every class below its own. A second program whose
/// subclass the first program does not have is refused through `mixed` too.
#[test]
fn a_subclass_of_a_restricted_class_another_program_adds_is_refused_through_mixed() {
    let library = format!(
        "{CALLER_LIBRARY}\nclass Vault {{\n    public function open(): string {{\n        return \"open\";\n    }}\n}}\n"
    );
    each_program_prints_its_own_with(
        "restricted-subclass-of-another-program",
        &library,
        [
            ("Caller::call(new Vault());\n", "refused\n"),
            (
                "class ShopVault extends Vault {\n}\n\nCaller::call(new ShopVault());\n",
                "refused\n",
            ),
        ],
        &[(
            "package.toml",
            "[[restrict]]\nuse = 'Vault::open'\nallow = ['Nowhere']\n",
        )],
    );
}

/// An allowed name that is a namespace allows that namespace only while no class has the name.
/// A second program that declares a class of that name refuses the library's call, which the
/// first program allows.
#[test]
fn an_allowed_namespace_another_program_declares_as_a_class_no_longer_allows() {
    let dir = library_tree(
        "allowed-namespace-made-a-class",
        "namespace Admin;\n\nuse Secret\\Vault;\n\nclass Door {\n    public static function open(): string {\n        return (new Vault())->open();\n    }\n}\n",
        "require './vault.nvs';\n\necho Admin\\Door::open(), \"\\n\";\n",
        "require './vault.nvs';\n\nclass Admin {\n}\n\necho Admin\\Door::open(), \"\\n\";\n",
    );
    write(&dir, "vault.nvs", &secret_class("Vault"));
    write(
        &dir,
        "package.toml",
        "[[restrict]]\nuse = 'Secret\\Vault::open'\nallow = ['Admin']\n",
    );
    let data = nvs_repo::scratch_private("warm-allowed-namespace-made-a-class");
    for _ in 0..2 {
        assert_eq!(ran(&dir, &data, "blog.nvs"), "open\n", "blog.nvs");
        let out = nvs(&dir, &data, &["run", "shop.nvs"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.code() != Some(0) && stderr.contains("E0664"),
            "shop.nvs: {}{stderr}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
    drop(fs::remove_dir_all(&dir));
}

/// `Match::attribute<Timeout>()` in a library reads the attribute on every routed method of the
/// program that runs. A second program's routed method is read too.
#[test]
fn a_route_attribute_in_a_library_reads_the_routed_methods_of_the_program_that_runs() {
    each_program_prints_its_own(
        "route-attribute-in-a-library",
        "repeatable attribute Timeout on method { seconds: int }\n\nclass Show {\n    public static function timeout(string $path): void {\n        ?Core\\Router\\Match $route = Core\\Router::match(Core\\Http\\Method::Get, $path);\n        echo $route?->attribute<Timeout>()?->seconds ?? 0, \"\\n\";\n    }\n}\n\nclass BlogPage {\n    #[Core\\Route(path: \"/blog\", method: Core\\Http\\Method::Get)]\n    #[Core\\Access(allow: Core\\Audience::Public)]\n    #[Timeout(seconds: 5)]\n    public function show(): void {}\n}\n",
        [
            ("Show::timeout(\"/blog\");\n", "5\n"),
            (
                "class ShopPage {\n    #[Core\\Route(path: \"/shop\", method: Core\\Http\\Method::Get)]\n    #[Core\\Access(allow: Core\\Audience::Public)]\n    #[Timeout(seconds: 9)]\n    public function show(): void {}\n}\n\nShow::timeout(\"/shop\");\n",
                "9\n",
            ),
        ],
    );
}

/// `Core\Program::classes<Plugin>()` in a library lists a class only where the folder its file
/// is loaded from is `discoverable`. A second program that loads the same file from a folder
/// that is not lists nothing.
#[test]
fn a_class_query_in_a_library_reads_whether_each_class_is_discoverable() {
    let dir = library_tree(
        "class-query-reads-discoverable",
        "namespace Lib;\n\ninterface Plugin {\n}\n\nclass Lister {\n    public static function show(): void {\n        foreach (Core\\Program::classes<Plugin>() as var $class) {\n            echo $class->name, \"\\n\";\n        }\n        echo \"end\\n\";\n    }\n}\n",
        "autoload('./plugins', {prefix: 'Plugins', code: true, discoverable: true});\n\nLib\\Lister::show();\n",
        "autoload('./plugins', {prefix: 'Plugins', code: true});\n\nLib\\Plugin $plugin = new Plugins\\Extra();\nLib\\Lister::show();\n",
    );
    fs::create_dir_all(dir.join("plugins")).expect("the case's directory takes a folder");
    write(
        &dir.join("plugins"),
        "Extra.nvs",
        "<?nvs\nnamespace Plugins;\n\nuse Lib\\Plugin;\n\nclass Extra implements Plugin {\n}\n",
    );
    let data = nvs_repo::scratch_private("warm-class-query-reads-discoverable");
    for _ in 0..2 {
        assert_eq!(
            ran(&dir, &data, "blog.nvs"),
            "Plugins\\Extra\nend\n",
            "blog.nvs"
        );
        assert_eq!(ran(&dir, &data, "shop.nvs"), "end\n", "shop.nvs");
    }
    drop(fs::remove_dir_all(&dir));
}

/// An `extend` block may extend a class of another package. Once the class's folder is no longer a
/// package, the class is the application's own, and the stored check of the block's file, whose
/// text did not change, reports it.
#[test]
fn an_extend_block_reads_the_package_of_the_class_it_extends() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join("extend-reads-the-package");
    drop(fs::remove_dir_all(&dir));
    let vendor = dir.join("vendor").join("acme").join("shop");
    fs::create_dir_all(vendor.join("src")).expect("the target's scratch directory is writable");
    write(&dir, "nvs.toml", CONFIG);
    write(
        &dir,
        "app.nvs",
        "<?nvs\nnamespace App;\n\nuse Acme\\Shop\\Order;\nuse App\\OrderTools;\n\nautoload('./vendor/acme/shop/src', {prefix: 'Acme\\Shop', code: true});\n\nextend Order as OrderTools {\n    public function doubled(): int {\n        return $this->total * 2;\n    }\n}\n\necho (new Order(2))->doubled(), \"\\n\";\n",
    );
    write(
        &vendor.join("src"),
        "Order.nvs",
        "<?nvs\nnamespace Acme\\Shop;\n\nclass Order {\n    public function constructor(public int $total) {}\n}\n",
    );
    write(&vendor, "package.toml", "[package]\nname = 'Acme\\Shop'\n");
    let data = nvs_repo::scratch_private("warm-extend-reads-the-package");
    assert_eq!(ran(&dir, &data, "app.nvs"), "4\n");
    fs::remove_file(vendor.join("package.toml")).expect("the package file is removed");
    let out = nvs(&dir, &data, &["run", "app.nvs"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.code() != Some(0) && stderr.contains("E0337"),
        "{}{stderr}",
        String::from_utf8_lossy(&out.stdout)
    );
    drop(fs::remove_dir_all(&dir));
}

/// A string literal converted to `class<T>` in a library names a class. A first program that
/// declares the class runs, and a second program that has no class of that name does not compile.
#[test]
fn a_class_name_literal_in_a_library_reads_whether_the_program_declares_the_class() {
    let dir = library_tree(
        "class-name-literal",
        "interface Plugin {\n}\n\nclass Show {\n    public static function name(): void {\n        class<Plugin> $class = \"Extra\" as class<Plugin>;\n        echo \"found\\n\";\n    }\n}\n",
        "class Extra implements Plugin {\n}\n\nShow::name();\n",
        "Show::name();\n",
    );
    let data = nvs_repo::scratch_private("warm-class-name-literal");
    for _ in 0..2 {
        assert_eq!(ran(&dir, &data, "blog.nvs"), "found\n", "blog.nvs");
        let out = nvs(&dir, &data, &["run", "shop.nvs"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("`Extra` is not declared"),
            "shop.nvs has no `Extra`: {}{stderr}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
    drop(fs::remove_dir_all(&dir));
}

/// A property whose `get` hook reads its own value may be read in a subclass's constructor only
/// once `parent::constructor` gave it one. An edit of the hook in the parent's file makes the
/// subclass's constructor, whose file did not change, fail to compile.
#[test]
fn a_hook_that_starts_to_read_its_property_is_checked_in_each_subclass() {
    let base = |get: &str| {
        format!(
            "<?nvs\nabstract class Base {{\n    public int $count {{\n        get => {get};\n    }}\n\n    public function constructor() {{\n        $this->count = 1;\n    }}\n}}\n"
        )
    };
    let dir = library_tree(
        "hook-reads-its-property",
        "",
        "require './base.nvs';\nrequire './child.nvs';\n\necho (new Child())->count, \"\\n\";\n",
        "",
    );
    write(&dir, "base.nvs", &base("5"));
    write(
        &dir,
        "child.nvs",
        "<?nvs\nclass Child extends Base {\n    public function constructor() {\n        echo $this->count, \"\\n\";\n        parent::constructor();\n    }\n}\n",
    );
    let data = nvs_repo::scratch_private("warm-hook-reads-its-property");
    assert_eq!(ran(&dir, &data, "blog.nvs"), "5\n5\n");
    write(&dir, "base.nvs", &base("$this->count"));
    let out = nvs(&dir, &data, &["run", "blog.nvs"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.code() != Some(0) && stderr.contains("child.nvs"),
        "{}{stderr}",
        String::from_utf8_lossy(&out.stdout)
    );
    drop(fs::remove_dir_all(&dir));
}

/// The ways of starting the tree [`every_command_after_any_other_does_the_work_it_does_after_itself`]
/// crosses: a program check, a folder check, a run, a test run and a server's start.
const ORDERED: [&str; 5] = ["check", "folder", "run", "test", "serve"];

/// The counts one start of `way` printed: its `compile:` lines' `key=value` pairs, or a server's
/// `program loaded` record's counts. A server's `whole` is `hit` or `miss`, as the line's is.
fn counted(way: &str, dir: &Path, data: &Path) -> BTreeMap<String, String> {
    if way == "serve" {
        let served = Served::start(dir, data).loaded();
        let mut counts = BTreeMap::new();
        for field in ["checked", "lowered", "emitted"] {
            counts.insert(field.to_owned(), recorded(&served, field).to_string());
        }
        for whole in ["hit", "miss"] {
            if served.contains(&format!("\"whole\":\"{whole}\"")) {
                counts.insert("whole".to_owned(), whole.to_owned());
            }
        }
        return counts;
    }
    let args: &[&str] = match way {
        "check" => &["check", "--count", "app.nvs"],
        "folder" => &["check", "--count", "."],
        "run" => &["run", "--count", "app.nvs"],
        _ => &["test", "--count", "app_test.nvs"],
    };
    let out = passes(dir, data, args);
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter_map(|line| line.strip_prefix("compile: "))
        .flat_map(|line| line.split(' '))
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

/// The columns of `counts` named by `columns`, with the manifest's `whole` beside them, so a
/// failure shows whether either start took its manifest.
fn columns(counts: &BTreeMap<String, String>, columns: &[&str]) -> String {
    columns
        .iter()
        .chain(&["whole"])
        .map(|column| {
            let value = counts.get(*column).map_or("-", String::as_str);
            format!("{column}={value}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every command shares the store, so another command between two starts of a command changes
/// none of its work. For every ordered pair `A`, `B` of [`ORDERED`] on one tree: `B` right after
/// `A`, in `B`, `A`, `B`, reads, checks and lowers what `B` after `B` does. A test part is keyed
/// apart from a run part, so `B` after `A` alone may lower what `A` never lowered; the first `B`
/// lowers that once. Whether a start took its manifest is shown beside the counts, and is no
/// failure by itself.
#[test]
fn every_command_after_any_other_does_the_work_it_does_after_itself() {
    let parts = SIZES[0];
    let dir = tree("after-another", parts);
    let mut twice = BTreeMap::new();
    for way in ORDERED {
        let data = nvs_repo::scratch_private_for_socket("o", "run/serve-99999-1700000000000.new");
        counted(way, &dir, data.path());
        let counts = counted(way, &dir, data.path());
        assert!(
            counts.contains_key("checked") || counts.get("whole").is_some_and(|w| w == "hit"),
            "{way} printed no count: {counts:?}"
        );
        twice.insert(way, counts);
    }
    let mut failures = Vec::new();
    for first in ORDERED {
        for then in ORDERED.into_iter().filter(|then| *then != first) {
            let data =
                nvs_repo::scratch_private_for_socket("o", "run/serve-99999-1700000000000.new");
            counted(then, &dir, data.path());
            counted(first, &dir, data.path());
            let last = counted(then, &dir, data.path());
            let compared = ["records", "checked", "lowered"];
            let (after, alone) = (columns(&last, &compared), columns(&twice[then], &compared));
            let differs = compared
                .iter()
                .any(|column| last.get(*column) != twice[then].get(*column));
            if differs {
                failures.push(format!(
                    "{then} after {first}: {after}; {then} after {then}: {alone}"
                ));
            }
        }
    }
    assert_eq!(failures, Vec::<String>::new(), "a command did other work");
    drop(fs::remove_dir_all(&dir));
}

/// The three texts of part 5 the turns of [`run_test_and_serve_in_turn_write_each_part_once`]
/// write. Each keeps the method's value, so the test still passes.
const TURN_BODIES: [&str; 3] = [
    "5 + Part4::value()",
    "(Part4::value() + 5)",
    "Part4::value() + 5",
];

/// `nvs run`, `nvs test` and a server's start, in turn, after each of three edits to one body.
/// Every file of the store is written once in a turn at most: no command replaces what another
/// command of the same turn wrote.
#[test]
fn run_test_and_serve_in_turn_write_each_part_once() {
    let parts = SIZES[0];
    let dir = tree("in-turn", parts);
    let data = nvs_repo::scratch_private_for_socket("t", "run/serve-99999-1700000000000.new");
    let cache = data.path().join("cache");
    let mut writes = Writes::default();
    for (turn, body) in std::iter::once(None)
        .chain(TURN_BODIES.map(Some))
        .enumerate()
    {
        if let Some(body) = body {
            write(
                &dir,
                "part5.nvs",
                &part(5, 5).replace("Part4::value() + 5", body),
            );
        }
        passes(&dir, data.path(), &["run", "app.nvs"]);
        writes.take(&cache);
        passes(&dir, data.path(), &["test", "app_test.nvs"]);
        writes.take(&cache);
        Served::start(&dir, data.path()).loaded();
        writes.take(&cache);
        assert_eq!(
            writes.twice(),
            Vec::<String>::new(),
            "written twice in turn {turn}"
        );
    }
    drop(fs::remove_dir_all(&dir));
}

/// After one body edit, `nvs run`, a development server's start and `nvs test` each lower the
/// edited file alone and check no file the run checked. A server places its code per file, so
/// its parts and hint are keyed apart from the run's, and none of the three replaces what
/// another wrote: a second start of each writes nothing.
#[test]
fn no_command_replaces_another_commands_program_part_or_hint() {
    let parts = SIZES[0];
    let dir = tree("no-replace", parts);
    let data = nvs_repo::scratch_private_for_socket("n", "run/serve-99999-1700000000000.new");
    let cache = data.path().join("cache");
    passes(&dir, data.path(), &["run", "app.nvs"]);
    passes(&dir, data.path(), &["test", "app_test.nvs"]);
    Served::start(&dir, data.path()).loaded();
    let mut writes = Writes::default();
    writes.take(&cache);
    writes.twice();
    write(
        &dir,
        "part5.nvs",
        &part(5, 5).replace("Part4::value() + 5", TURN_BODIES[0]),
    );
    let run = passes(&dir, data.path(), &["run", "--count", "app.nvs"]);
    let line = String::from_utf8_lossy(&run.stderr);
    assert_eq!(compiled(&run, "lowered"), 1, "the edited file: {line}");
    writes.take(&cache);
    let served = Served::start(&dir, data.path()).loaded();
    assert_eq!(recorded(&served, "lowered"), 1, "the edited file: {served}");
    assert_eq!(
        recorded(&served, "checked"),
        0,
        "the run checked it: {served}"
    );
    writes.take(&cache);
    let test = passes(&dir, data.path(), &["test", "--count", "app_test.nvs"]);
    let line = String::from_utf8_lossy(&test.stderr);
    assert_eq!(compiled(&test, "lowered"), 1, "the edited file: {line}");
    assert_eq!(compiled(&test, "checked"), 0, "the run checked it: {line}");
    writes.take(&cache);
    // A second start of each way misses no manifest, so each writes nothing.
    passes(&dir, data.path(), &["run", "app.nvs"]);
    passes(&dir, data.path(), &["test", "app_test.nvs"]);
    Served::start(&dir, data.path()).loaded();
    writes.take(&cache);
    assert_eq!(writes.twice(), Vec::<String>::new(), "a file written twice");
    drop(fs::remove_dir_all(&dir));
}

/// `nvs run` reads every record `nvs check` wrote: one function keys a record for every command,
/// so the run checks no file.
#[test]
fn a_run_after_a_check_checks_no_file() {
    for parts in SIZES {
        let dir = tree("check-then-run", parts);
        let data = nvs_repo::scratch_private("warm-check-then-run");
        let first = check(&dir, &data);
        assert_eq!(compiled(&first, "checked"), parts + 1, "every file, cold");
        let run = passes(&dir, &data, &["run", "--count", "app.nvs"]);
        let line = String::from_utf8_lossy(&run.stderr);
        assert_eq!(compiled(&run, "checked"), 0, "no file: {line}");
        assert_eq!(compiled(&run, "records"), parts + 1, "every record: {line}");
        drop(fs::remove_dir_all(&dir));
    }
}

/// `nvs test` reads the records `nvs check` wrote, and checks only the test file, which the
/// check never loaded.
#[test]
fn a_test_after_a_check_checks_no_unchanged_file() {
    for parts in SIZES {
        let dir = tree("check-then-test", parts);
        let data = nvs_repo::scratch_private("warm-check-then-test");
        check(&dir, &data);
        let test = passes(&dir, &data, &["test", "--count", "app_test.nvs"]);
        let line = String::from_utf8_lossy(&test.stderr);
        assert_eq!(
            compiled(&test, "records"),
            parts,
            "every part's record: {line}"
        );
        assert_eq!(compiled(&test, "checked"), 1, "the test file alone: {line}");
        drop(fs::remove_dir_all(&dir));
    }
}

/// A server's start reads the records `nvs run` wrote. A server takes no manifest of a run, so
/// it starts from the records and checks no file.
#[test]
fn a_server_start_after_a_run_checks_no_file() {
    for parts in SIZES {
        let dir = tree("run-then-serve", parts);
        let data = nvs_repo::scratch_private_for_socket("r", "run/serve-99999-1700000000000.new");
        passes(&dir, data.path(), &["run", "app.nvs"]);
        let served = Served::start(&dir, data.path()).loaded();
        assert_eq!(
            recorded(&served, "checked"),
            0,
            "no file at {parts} parts: {served}"
        );
        drop(fs::remove_dir_all(&dir));
    }
}

/// The tree of [`a_warm_start_reports_what_a_cold_one_does_after_every_input_moves`]: the
/// vendored package `Shop\Disk`, which lists `env` as optional and whose file uses
/// `Core\Str::upper`, a pattern and a database host, loaded through an `autoload` line of
/// `features`.
fn inputs_tree(case: &str, features: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join(case);
    drop(fs::remove_dir_all(&dir));
    let package = dir.join("vendor").join("shop").join("disk");
    let src = package.join("src");
    fs::create_dir_all(&src).expect("the target's scratch directory is writable");
    write(
        &src,
        "Store.nvs",
        "<?nvs\nnamespace Shop\\Disk;\n\nfinal class Store\n{\n    public static function force(): string\n    {\n        Core\\Env::get('HOME');\n        return Core\\Str::upper(\"reached\");\n    }\n\n    public static function atomic(): Core\\Regex\\Pattern\n    {\n        return Core\\Regex::compile(\"(?=x|(x))\\\\1x\");\n    }\n\n    public static function reach(): void\n    {\n        Core\\Db::open({\n            driver: Core\\Db\\Driver::Postgres,\n            host: \"db.example.test\",\n            database: \"shop\",\n            user: \"app\",\n            password: \"hunter2\",\n        });\n    }\n}\n",
    );
    write(&package, "package.toml", PACKAGE_OPTIONAL);
    inputs_entry(&dir, features);
    write(
        &dir,
        "package.toml",
        "[grants]\n'Shop\\Disk\\*' = [\"env\"]\n",
    );
    write(&dir, "nvs.toml", CONFIG);
    dir
}

/// `Shop\Disk`'s `package.toml`, with `env` optional.
const PACKAGE_OPTIONAL: &str =
    "[package]\nname = 'Shop\\Disk'\n\n[capabilities]\nrequired = []\noptional = [\"env\"]\n";

/// Writes the entry of [`inputs_tree`], whose `autoload` line gives the package's files
/// `features`.
fn inputs_entry(dir: &Path, features: &str) {
    write(
        dir,
        "app.nvs",
        &format!(
            "<?nvs\nautoload('./vendor/shop/disk/src', {{prefix: 'Shop\\Disk', {features}}});\n\ntry {{\n    echo Shop\\Disk\\Store::force(), \"\\n\";\n}} catch (RuntimeError $e) {{\n    echo \"thrown\\n\";\n}}\n"
        ),
    );
}

/// After each input of a check moves in turn, `nvs check` and `nvs run` that start from the
/// records the starts before them wrote report what a start with an empty data folder reports.
/// The inputs are an extension pin, a `[[restrict]]` entry, a `[grants]` line, an optional
/// capability made required, a backtracking policy, a `[capabilities]` block, the file's
/// `autoload` features and the package's file list. Each is in the record's key, or a pass over
/// the records decides it on every start.
#[test]
fn a_warm_start_reports_what_a_cold_one_does_after_every_input_moves() {
    let every =
        "code: true, routes: true, commands: true, tests: true, discoverable: true, links: true";
    let dir = inputs_tree("every-input", every);
    let warm = nvs_repo::scratch_private("warm-every-input");
    let package = dir.join("vendor").join("shop").join("disk");
    let commands: [&[&str]; 2] = [&["check", "app.nvs"], &["run", "app.nvs"]];
    let compare = |what: &str| {
        let cold = nvs_repo::scratch_private("cold-every-input");
        for args in commands {
            let fresh = outcome(&nvs(&dir, &cold, args));
            let kept = outcome(&nvs(&dir, &warm, args));
            assert_eq!(kept, fresh, "a warm `nvs {}` after {what}", args[0]);
        }
    };
    compare("the first start");
    geo_extension(&dir, &warm, "km");
    compare("an extension pinned");
    geo_extension(&dir, &warm, "mi");
    compare("another extension pin");
    write(&dir, "nvs.toml", CONFIG);
    compare("the extension removed");
    write(
        &package,
        "package.toml",
        &format!(
            "{PACKAGE_OPTIONAL}\n[[restrict]]\nuse = 'Core\\Str::upper'\nallow = ['Shop\\Disk\\Other\\*']\n"
        ),
    );
    compare("a new restriction");
    write(&package, "package.toml", PACKAGE_OPTIONAL);
    compare("the restriction removed");
    write(&dir, "package.toml", "[grants]\n'Shop\\Disk\\*' = []\n");
    compare("a removed grant");
    write(
        &package,
        "package.toml",
        "[package]\nname = 'Shop\\Disk'\n\n[capabilities]\nrequired = [\"env\"]\noptional = []\n",
    );
    compare("the optional capability made required");
    write(&package, "package.toml", PACKAGE_OPTIONAL);
    write(
        &dir,
        "package.toml",
        "[grants]\n'Shop\\Disk\\*' = [\"env\"]\n",
    );
    compare("the grant given back");
    for policy in ["deny", "warn", "allow"] {
        write(
            &dir,
            "nvs.toml",
            &config_with(&format!("[regex]\nbacktracking = \"{policy}\"\n")),
        );
        compare(&format!("the backtracking policy `{policy}`"));
    }
    for block in [
        "[capabilities.db]\nopen = [\"127.0.0.1\"]\n",
        "[capabilities.db]\nopen = [\"db.example.test\"]\n",
    ] {
        write(&dir, "nvs.toml", &config_with(block));
        compare(&format!("the capabilities {block:?}"));
    }
    write(&dir, "nvs.toml", CONFIG);
    inputs_entry(&dir, "code: true");
    compare("the package's files loaded with fewer features");
    inputs_entry(&dir, every);
    compare("every feature again");
    write(
        &dir.join("vendor"),
        "package-files.toml",
        "'Shop\\Disk' = [\"src/Store.nvs\"]\n",
    );
    compare("a package's file list");
    drop(fs::remove_dir_all(&dir));
}

/// A tree whose program documents a class with a `@see` of a Markdown heading, a `@see` of a
/// plain file and an `@example`, in a fresh directory named for `case`.
fn doc_tree(case: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join(case);
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(dir.join("examples")).expect("the target's scratch directory is writable");
    write(&dir, "guide.md", "# Guide\n\n## Install\n\nText.\n");
    write(&dir, "schema.sql", "create table price (id int);\n");
    write(
        &dir.join("examples"),
        "price.nvs",
        "<?nvs\nrequire '../app.nvs';\n",
    );
    write(
        &dir,
        "app.nvs",
        "<?nvs\n/// A price.\n///\n/// @see guide.md#install\n/// @see schema.sql\n/// @example examples/price.nvs\nclass Price {\n    public static function cents(): int {\n        return 1;\n    }\n}\n\necho Price::cents(), \"\\n\";\n",
    );
    write(&dir, "nvs.toml", CONFIG);
    dir
}

/// A file a doc comment tag names is read by every start. After the heading a `@see` names is
/// deleted, or the file a `@see` or an `@example` names is deleted, an `nvs check` or `nvs run`
/// that starts from the records and the manifest the last start wrote reports what a start with
/// an empty data folder reports.
#[test]
fn a_file_a_doc_tag_names_reaches_a_warm_start() {
    let edits: [(&str, &str, Option<&str>); 3] = [
        ("heading", "guide.md", Some("# Guide\n\nText.\n")),
        ("see", "schema.sql", None),
        ("example", "examples/price.nvs", None),
    ];
    let commands: [&[&str]; 2] = [&["check", "app.nvs"], &["run", "app.nvs"]];
    for (kind, name, text) in edits {
        for command in commands {
            let dir = doc_tree(&format!("doc-{kind}-{}", command[0]));
            let warm = nvs_repo::scratch_private("warm-doc");
            let first = nvs(&dir, &warm, command);
            assert_eq!(first.status.code(), Some(0), "{:?}", outcome(&first));
            match text {
                Some(text) => write(&dir, name, text),
                None => fs::remove_file(dir.join(name)).expect("the named file is deleted"),
            }
            let cold = nvs_repo::scratch_private("cold-doc");
            let expected = outcome(&nvs(&dir, &cold, command));
            assert_ne!(expected.0, Some(0), "a cold start reports the {kind} edit");
            assert_eq!(
                outcome(&nvs(&dir, &warm, command)),
                expected,
                "`nvs {}` after the {kind} edit",
                command[0]
            );
            drop(fs::remove_dir_all(&dir));
        }
    }
}

/// A check that asks about every class above a class reads the header of each class on the way.
/// After a class two files up stops extending `RuntimeError`, a `catch` of the class below it, an
/// `assertThrows` of it and a `#[Core\Deprecated]` `replace` that names a deleted class each
/// report from a warm start what they report from an empty data folder. So does a constant in a
/// type position that is declared two classes up, after the class between stops extending the
/// one that declares it, and after its value changes: the walk up reads the class graph and the
/// table of constant values, and both reads are recorded too. And so does a constant found through
/// a parent after the parent's file changes the `use` line its `extends` resolves through.
#[test]
fn a_change_above_a_class_reaches_a_warm_check() {
    /// A case: its name, its files, the file it edits with the new text, and the file it checks.
    type Case = (
        &'static str,
        &'static [(&'static str, &'static str)],
        (&'static str, &'static str),
        &'static str,
    );
    const ERROR: &str = "<?nvs\nclass ShopError extends RuntimeError {}\n";
    const SHOP: &str = "<?nvs\nrequire './error.nvs';\nclass Shop extends ShopError {}\n";
    const PLAIN: &str = "<?nvs\nclass ShopError {}\n";
    const BASE: &str = "<?nvs\nclass Base {\n    public const string KIND = 'a';\n}\n";
    const MIDDLE: &str = "<?nvs\nrequire './base.nvs';\nclass Middle extends Base {}\n";
    const CHILD: &str = "<?nvs\nrequire './middle.nvs';\nclass Child extends Middle {}\n";
    const KIND: &str = "<?nvs\nrequire './child.nvs';\nvar $kind = fn(Child::KIND $kind): string => $kind;\necho $kind('a');\n";
    let cases: [Case; 6] = [
        (
            "catch",
            &[
                ("error.nvs", ERROR),
                ("shop.nvs", SHOP),
                (
                    "app.nvs",
                    "<?nvs\nrequire './shop.nvs';\ntry {\n    echo 1;\n} catch (Shop $e) {\n    echo 2;\n}\n",
                ),
            ],
            ("error.nvs", PLAIN),
            "app.nvs",
        ),
        (
            "throws",
            &[
                ("error.nvs", ERROR),
                ("shop.nvs", SHOP),
                (
                    "app_test.nvs",
                    "<?nvs\nrequire './shop.nvs';\nuse Core\\Test;\nfinal class ShopTest {\n    #[Test]\n    public function throws(): void {\n        Test::assertThrows(fn() => 1, Shop::class);\n    }\n}\n",
                ),
            ],
            ("error.nvs", PLAIN),
            "app_test.nvs",
        ),
        (
            "replace",
            &[
                ("store.nvs", "<?nvs\nclass Store {}\n"),
                (
                    "app.nvs",
                    "<?nvs\nrequire './store.nvs';\n#[Core\\Deprecated(replace: 'Store')]\nclass Blog {}\necho 1;\n",
                ),
            ],
            ("store.nvs", "<?nvs\nclass Shop {}\n"),
            "app.nvs",
        ),
        (
            "constant",
            &[
                ("base.nvs", BASE),
                ("middle.nvs", MIDDLE),
                ("child.nvs", CHILD),
                ("app.nvs", KIND),
            ],
            (
                "middle.nvs",
                "<?nvs\nrequire './base.nvs';\nclass Middle {}\n",
            ),
            "app.nvs",
        ),
        (
            "value",
            &[
                ("base.nvs", BASE),
                ("middle.nvs", MIDDLE),
                ("child.nvs", CHILD),
                ("app.nvs", KIND),
            ],
            (
                "base.nvs",
                "<?nvs\nclass Base {\n    public const string KIND = 'b';\n}\n",
            ),
            "app.nvs",
        ),
        (
            "use",
            &[
                (
                    "shop.nvs",
                    "<?nvs\nnamespace Shop;\n\nclass Base {\n    public const string KIND = 'a';\n}\n",
                ),
                (
                    "blog.nvs",
                    "<?nvs\nnamespace Blog;\n\nclass Base {\n    public const string KIND = 'b';\n}\n",
                ),
                (
                    "middle.nvs",
                    "<?nvs\nrequire './shop.nvs';\nrequire './blog.nvs';\nuse Shop\\Base;\n\nclass Middle extends Base {}\n",
                ),
                (
                    "app.nvs",
                    "<?nvs\nrequire './middle.nvs';\nvar $kind = fn(Middle::KIND $kind): string => $kind;\necho $kind('a');\n",
                ),
            ],
            (
                "middle.nvs",
                "<?nvs\nrequire './shop.nvs';\nrequire './blog.nvs';\nuse Blog\\Base;\n\nclass Middle extends Base {}\n",
            ),
            "app.nvs",
        ),
    ];
    for (case, files, (name, text), entry) in cases {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("warm-start")
            .join(format!("above-{case}"));
        drop(fs::remove_dir_all(&dir));
        fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
        for (file, body) in files {
            write(&dir, file, body);
        }
        write(&dir, "nvs.toml", CONFIG);
        let command = ["check", entry];
        let warm = nvs_repo::scratch_private("warm-above");
        let first = nvs(&dir, &warm, &command);
        assert_eq!(
            first.status.code(),
            Some(0),
            "{case}: {:?}",
            outcome(&first)
        );
        write(&dir, name, text);
        let cold = nvs_repo::scratch_private("cold-above");
        let expected = outcome(&nvs(&dir, &cold, &command));
        assert_ne!(expected.0, Some(0), "a cold check reports the {case} edit");
        assert_eq!(
            outcome(&nvs(&dir, &warm, &command)),
            expected,
            "a warm check after the {case} edit"
        );
        drop(fs::remove_dir_all(&dir));
    }
}

/// A warm check gives the cold check's answer after an edit of a declaration that a check reads
/// only through another one: an alias its alias expands through, in a type and in an attribute's
/// fields, and the attributes a `Core\Attributes` retrieval folds from a property that a
/// constructor parameter shares its name with, which the retrieval's name check finds on the
/// constructor first.
#[test]
fn a_change_read_through_another_declaration_reaches_a_warm_check() {
    /// A case: its name, its files, the file it edits with the new text, and the file it checks.
    type Case = (
        &'static str,
        &'static [(&'static str, &'static str)],
        (&'static str, &'static str),
        &'static str,
    );
    const PRICE: &str = "<?nvs\ntype Price = int;\n";
    const PRICE_TEXT: &str = "<?nvs\ntype Price = string;\n";
    const MONEY: &str = "<?nvs\nrequire './price.nvs';\ntype Money = array<Price>;\n";
    let cases: [Case; 3] = [
        (
            "alias",
            &[
                ("price.nvs", PRICE),
                ("money.nvs", MONEY),
                (
                    "app.nvs",
                    "<?nvs\nrequire './money.nvs';\nMoney $prices = [1];\necho 1;\n",
                ),
            ],
            ("price.nvs", PRICE_TEXT),
            "app.nvs",
        ),
        (
            "attribute-alias",
            &[
                ("price.nvs", PRICE),
                ("money.nvs", MONEY),
                (
                    "blog.nvs",
                    "<?nvs\nrequire './money.nvs';\nattribute Tag on method { prices: Money }\n",
                ),
                (
                    "app.nvs",
                    "<?nvs\nrequire './blog.nvs';\nclass Shop {\n    #[Tag(prices: [1])]\n    public function list(): void {}\n}\necho 1;\n",
                ),
            ],
            ("price.nvs", PRICE_TEXT),
            "app.nvs",
        ),
        (
            "property",
            &[
                (
                    "shop.nvs",
                    "<?nvs\nrepeatable attribute Mark on method, property { name: string }\nclass Shop {\n    #[Mark(name: 'a')]\n    public string $name = '';\n\n    public function constructor(string $name) {\n        $this->name = $name;\n    }\n}\n",
                ),
                (
                    "app.nvs",
                    "<?nvs\nrequire './shop.nvs';\n?{name: string} $mark = Core\\Attributes::get<Mark>(Shop::constructor, 'name');\necho $mark == null ? 'none' : 'one';\n",
                ),
            ],
            (
                "shop.nvs",
                "<?nvs\nrepeatable attribute Mark on method, property { name: string }\nclass Shop {\n    #[Mark(name: 'a')]\n    #[Mark(name: 'b')]\n    public string $name = '';\n\n    public function constructor(string $name) {\n        $this->name = $name;\n    }\n}\n",
            ),
            "app.nvs",
        ),
    ];
    let mut wrong = Vec::new();
    for (case, files, (name, text), entry) in cases {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("warm-start")
            .join(format!("through-{case}"));
        drop(fs::remove_dir_all(&dir));
        fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
        for (file, body) in files {
            write(&dir, file, body);
        }
        write(&dir, "nvs.toml", CONFIG);
        let command = ["check", entry];
        let warm = nvs_repo::scratch_private("warm-through");
        let first = nvs(&dir, &warm, &command);
        assert_eq!(
            first.status.code(),
            Some(0),
            "{case}: {:?}",
            outcome(&first)
        );
        write(&dir, name, text);
        let cold = nvs_repo::scratch_private("cold-through");
        let expected = outcome(&nvs(&dir, &cold, &command));
        assert_ne!(expected.0, Some(0), "a cold check reports the {case} edit");
        let got = outcome(&nvs(&dir, &warm, &command));
        if got != expected {
            wrong.push(format!(
                "{case}: the warm check gave {got:?}, the cold one {expected:?}"
            ));
        }
        drop(fs::remove_dir_all(&dir));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A warm run tests a write to a property after another file declares the property again
/// `covariant` in a class below the one the write names, as a cold run does. Whether a write is
/// tested reads the classes below that class and their property of that name.
#[test]
fn a_covariant_property_another_file_adds_reaches_a_warm_run() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("warm-start")
        .join("covariant-below");
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(&dir).expect("the target's scratch directory is writable");
    write(
        &dir,
        "base.nvs",
        "<?nvs\nclass Price {}\nclass Money extends Price {}\nclass Base {\n    public ?Price $price = null;\n}\n",
    );
    let child = |body: &str| {
        format!(
            "<?nvs\nrequire './base.nvs';\nclass Child extends Base {{\n{body}}}\nclass Shop {{\n    public static function make(): Base {{\n        return new Child();\n    }}\n}}\n"
        )
    };
    write(&dir, "child.nvs", &child(""));
    write(
        &dir,
        "app.nvs",
        "<?nvs\nrequire './child.nvs';\nBase $base = Shop::make();\n$base->price = new Price();\necho 'stored';\n",
    );
    write(&dir, "nvs.toml", CONFIG);
    let command = ["run", "app.nvs"];
    let warm = nvs_repo::scratch_private("warm-covariant");
    let first = nvs(&dir, &warm, &command);
    assert_eq!(first.status.code(), Some(0), "{:?}", outcome(&first));
    write(
        &dir,
        "child.nvs",
        &child("    public covariant ?Money $price = null;\n"),
    );
    let cold = nvs_repo::scratch_private("cold-covariant");
    let expected = outcome(&nvs(&dir, &cold, &command));
    assert_ne!(expected.0, Some(0), "a cold run tests the write");
    assert_eq!(outcome(&nvs(&dir, &warm, &command)), expected);
    drop(fs::remove_dir_all(&dir));
}

/// A running server reads each file a doc comment tag names again when it checks its program.
/// After the heading a `@see` names is deleted, `nvs reload` reports the program refused, as a
/// server started on the edited tree refuses it. The server runs in production, which watches
/// no file, so only the reload checks.
#[test]
fn a_reload_reads_the_file_a_doc_tag_names() {
    let dir = doc_tree("doc-serve");
    write(
        &dir,
        "nvs.toml",
        &CONFIG.replace("default = \"development\"", "default = \"production\""),
    );
    let data = nvs_repo::scratch_private_for_socket("w", "run/serve-99999-1700000000000.new");
    let served = Served::start(&dir, data.path());
    served.loaded();
    write(&dir, "guide.md", "# Guide\n\nText.\n");
    let reload = nvs(&dir, data.path(), &["reload"]);
    let (code, said) = outcome(&reload);
    assert_eq!(code, Some(1), "the program is refused: {said}");
    assert!(said.contains("#install"), "the missing heading: {said}");
    drop(served);
    drop(fs::remove_dir_all(&dir));
}
