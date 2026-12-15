//! An unchanged program starts from one manifest of every read
//! (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`): a second `nvs run`, `nvs test`,
//! `nvs build --compile` or server start of a program nothing changed parses, checks and lowers
//! no file, and any change to anything the start read is a miss.
//!
//! Every claim is a count, never a clock (`rule:programs/less-work-is-taken`): the `whole=`,
//! `tokens=`, `checked=`, `lowered=` and `emitted=` of `--count`'s `compile:` line, and the
//! `whole` of a server's `program loaded` record. The program is the large fixture (`large`),
//! with one class, `Shop1\Probe`, whose value the run prints, so an edit shows in the output.
//!
//! The equivalence cases are the safety net: after every kind of change, the run reports what a
//! run with an empty data folder reports. A difference there is a read the manifest does not
//! hold, never a reason to skip less.

mod large;

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// How long a server has to write its `program loaded` record before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// Every case's `nvs.toml`: a development server whose log is JSON, which carries a record's
/// counts, and whose timed check runs once an hour, so only the start compiles.
const CONFIG: &str = "[mode]\ndefault = \"development\"\n\n[log]\nformat = \"json\"\n\n\
                      [opcache]\nvalidate = \"hash\"\nrevalidate_freq = \"1h\"\nsettle = \"1m\"\n\n\
                      [server]\ndrain_timeout = \"5s\"\n";

/// The size of the store's header, which every payload follows: magic, format version,
/// environment hash, payload length and checksum.
const HEADER: usize = 4 + 2 + 32 + 8 + 32;

/// The magic a manifest's payload opens with.
const MANIFEST: &[u8; 4] = b"NVSM";

/// `Shop1\Probe`, whose `value` returns `value`. `extra` is put inside the class, before the
/// method.
fn probe(value: &str, extra: &str) -> String {
    format!(
        "<?nvs\nnamespace Shop1;\n\nclass Probe\n{{\n{extra}    public static function value(): int\n    {{\n        return {value};\n    }}\n}}\n"
    )
}

/// The large program in a fresh directory named for `case`, with `Shop1\Probe` beside the
/// copies, an entry that prints its value, a test program over it, and an empty `Over` folder
/// the entry probes in front of `Shop1`, so a class file written there shadows one in `Shop1`.
fn tree(case: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("whole-hit")
        .join(case);
    drop(fs::remove_dir_all(&dir));
    fs::create_dir_all(dir.join("Over")).expect("the target's scratch directory is writable");
    large::write(&dir, large::COPIES);
    let entry = large::entry(large::COPIES).replacen(
        "autoload('./Shop1', { prefix: 'Shop1',",
        "autoload(['./Over', './Shop1'], { prefix: 'Shop1',",
        1,
    );
    assert!(entry.contains("'./Over'"), "the entry probes `Over` first");
    write(
        &dir,
        "app.nvs",
        &format!("{entry}echo Shop1\\Probe::value(), \"\\n\";\n"),
    );
    write(&dir, "Shop1/Probe.nvs", &probe("41", ""));
    // Every copy, because each copy's classes name the next copy's. Only `Shop1` has tests.
    let autoloads: String = (1..=large::COPIES)
        .map(|k| {
            let tests = if k == 1 { ", tests: true" } else { "" };
            format!(
                "autoload('./Shop{k}', {{ prefix: 'Shop{k}', code: true, routes: true, commands: true{tests} }});\n"
            )
        })
        .collect();
    write(
        &dir,
        "app_test.nvs",
        &format!(
            "<?nvs\n{autoloads}\n\
             use Core\\Test;\n\nfinal class ProbeTest\n{{\n    #[Test]\n    public function seesTheProbe(): void\n    {{\n        \
             Test::assertSame(Shop1\\Probe::value(), 41);\n    }}\n}}\n"
        ),
    );
    write(&dir, "nvs.toml", CONFIG);
    dir
}

/// Writes `text` to `name` in `dir`, by one rename, so no reader sees half a file.
fn write(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    let temp = path.with_extension("tmp");
    fs::write(&temp, text).expect("the case's directory takes a file");
    fs::rename(&temp, &path).expect("the case's file is replaced");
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

/// The value of `field` on the `compile:` line `--count` printed on `out`'s standard error, or
/// `None` where there is no such line.
fn field(out: &Output, field: &str) -> Option<String> {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let line = stderr
        .lines()
        .find_map(|line| line.strip_prefix("compile: "))?;
    line.split(' ')
        .find_map(|pair| pair.strip_prefix(&format!("{field}=")))
        .map(str::to_owned)
}

/// The count `name` on `out`'s `compile:` line, which must be there.
fn count(out: &Output, name: &str) -> usize {
    field(out, name)
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| {
            panic!(
                "a `{name}` count on the `compile:` line: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        })
}

/// Asserts `out`'s `compile:` line is a whole hit that parsed, checked, lowered and emitted no
/// file. `what` names the start.
fn hit(out: &Output, what: &str) {
    assert_eq!(
        field(out, "whole").as_deref(),
        Some("hit"),
        "{what}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    for name in ["tokens", "checked", "lowered", "emitted"] {
        assert_eq!(count(out, name), 0, "{what}: {name}");
    }
}

/// What a run reports: its exit status, its output and its standard error.
fn report(out: &Output) -> (Option<i32>, String, String) {
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// `nvs run app.nvs` in `dir` over a data folder nothing wrote before.
fn cold_run(dir: &Path) -> (Option<i32>, String, String) {
    let data = nvs_repo::scratch_private("whole-cold");
    report(&nvs(dir, &data, &["run", "app.nvs"]))
}

/// A second `nvs run` of the large program, unchanged, parses, checks and lowers no file, and
/// prints what the first run printed.
#[test]
fn an_unchanged_run_parses_checks_and_lowers_no_file() {
    let dir = tree("run");
    let data = nvs_repo::scratch_private("whole-run");
    let args = ["run", "--count", "app.nvs"];
    let cold = passes(&dir, &data, &args);
    assert_eq!(field(&cold, "whole").as_deref(), Some("miss"), "cold");
    assert!(count(&cold, "checked") > 0, "the cold run checks");
    let warm = passes(&dir, &data, &args);
    hit(&warm, "a warm run");
    assert_eq!(count(&warm, "records"), 0, "no record is decoded");
    assert_eq!(warm.stdout, b"ready\n41\n", "the same output");
    drop(fs::remove_dir_all(&dir));
}

/// `nvs server app.nvs` in `dir` over `data`, killed when dropped.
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

/// A second `nvs test`, `nvs build --compile` and server start of the large program, unchanged,
/// each read the manifest their own command kind wrote, and parse no file.
#[test]
fn an_unchanged_test_build_and_server_start_parse_no_file() {
    let dir = tree("kinds");
    let data = nvs_repo::scratch_private("whole-kinds");
    let test = ["test", "--count", "app_test.nvs"];
    passes(&dir, &data, &test);
    hit(&passes(&dir, &data, &test), "a warm `nvs test`");

    let build = [
        "build",
        "--compile",
        "--count",
        "app.nvs",
        "-o",
        "app-built",
    ];
    let cold = passes(&dir, &data, &build);
    assert_eq!(
        field(&cold, "whole").as_deref(),
        Some("miss"),
        "a build does not read the run's manifest"
    );
    hit(&passes(&dir, &data, &build), "a warm `nvs build --compile`");

    let served = nvs_repo::scratch_private_for_socket("h", "run/serve-99999-1700000000000.new");
    let first = Served::start(&dir, served.path()).loaded();
    assert!(
        first.contains("\"whole\":\"miss\""),
        "a cold start: {first}"
    );
    let warm = Served::start(&dir, served.path()).loaded();
    assert!(warm.contains("\"whole\":\"hit\""), "a warm start: {warm}");
    drop(fs::remove_dir_all(&dir));
}

/// A server start that misses its manifest names why in its `program loaded` record, in the
/// wording of the `compile:` line's `why=`: `none` with no manifest, and `changed:<file>` after
/// an edit. A start that takes its manifest names no cause.
// covers: tools:server/nvs-serve
#[test]
fn a_server_start_that_misses_its_manifest_names_why() {
    let dir = tree("why");
    let served = nvs_repo::scratch_private_for_socket("w", "run/serve-99999-1700000000000.new");
    let first = Served::start(&dir, served.path()).loaded();
    assert!(first.contains("\"why\":\"none\""), "a cold start: {first}");
    let app = fs::read_to_string(dir.join("app.nvs")).expect("the entry");
    write(&dir, "app.nvs", &format!("{app}\n// an edit\n"));
    let edited = Served::start(&dir, served.path()).loaded();
    assert!(
        edited.contains("\"why\":\"changed:app.nvs\""),
        "a start after an edit: {edited}"
    );
    let warm = Served::start(&dir, served.path()).loaded();
    assert!(warm.contains("\"whole\":\"hit\""), "a warm start: {warm}");
    assert!(!warm.contains("\"why\""), "a hit names no cause: {warm}");
    drop(fs::remove_dir_all(&dir));
}

/// The `compile:` line of `nvs run`, `nvs check` and `nvs test` counts the files parsed, the
/// `stat` calls, the store's reads and writes and the source files whose code was placed. A cold
/// run parses every file it loads, writes the store and places code. A warm run parses nothing,
/// writes nothing, and places code from the store it read.
#[test]
fn the_count_line_counts_parses_stats_store_work_and_placed_files() {
    let dir = tree("counted");
    let run = ["run", "--count", "app.nvs"];
    let data = nvs_repo::scratch_private("whole-counted-run");
    let cold = passes(&dir, &data, &run);
    let loaded = count(&cold, "loaded");
    assert!(loaded > 1, "a cold run loads the program");
    assert!(
        count(&cold, "parsed") >= loaded,
        "a cold run parses every file it loads"
    );
    assert!(count(&cold, "stat") > 0, "a cold run stats its probes");
    assert!(
        count(&cold, "store_reads") > 0,
        "a cold run looks in the store"
    );
    assert!(
        count(&cold, "store_writes") > 0,
        "a cold run writes its code"
    );
    assert!(
        count(&cold, "placed_files") > 1,
        "a cold run places each file's code"
    );

    let warm = passes(&dir, &data, &run);
    hit(&warm, "a warm `nvs run`");
    assert_eq!(count(&warm, "parsed"), 0, "a warm run parses nothing");
    assert_eq!(count(&warm, "store_writes"), 0, "a warm run writes nothing");
    assert!(
        count(&warm, "stat") > 0,
        "a warm run stats what its manifest saw absent"
    );
    assert!(
        count(&warm, "store_reads") > 0,
        "a warm run reads its manifest and code"
    );
    assert_eq!(
        count(&warm, "placed_files"),
        count(&cold, "placed_files"),
        "a warm run places the code of every file a cold run placed"
    );

    let data = nvs_repo::scratch_private("whole-counted-check");
    let check = passes(&dir, &data, &["check", "--count", "app.nvs"]);
    assert!(count(&check, "parsed") >= count(&check, "loaded"));
    assert!(
        count(&check, "store_writes") > 0,
        "a cold check writes its records"
    );
    count(&check, "store_reads");
    count(&check, "stat");

    let data = nvs_repo::scratch_private("whole-counted-test");
    let test = passes(&dir, &data, &["test", "--count", "app_test.nvs"]);
    assert!(count(&test, "parsed") >= count(&test, "loaded"));
    assert!(
        count(&test, "lowered") > 1,
        "a cold test lowers its program"
    );
    assert!(count(&test, "emitted") > 0, "a cold test emits its code");
    assert!(
        count(&test, "placed_files") > 1,
        "a cold test places its code"
    );
    assert!(
        count(&test, "store_writes") > 0,
        "a cold test writes its code"
    );
    count(&test, "functions");
    count(&test, "reused");
    count(&test, "stat");
    count(&test, "store_reads");
    drop(fs::remove_dir_all(&dir));
}

/// One kind of change: a name, and what it does to the tree.
type Change = (&'static str, Box<dyn Fn(&Path)>);

/// Every kind of change the miss case applies, in order, each on the tree the one before left.
fn changes() -> Vec<Change> {
    let ledger = nvs_repo::path("tests/conformance/ext/fixtures");
    vec![
        (
            "a body edit",
            Box::new(|dir: &Path| write(dir, "Shop1/Probe.nvs", &probe("42", ""))),
        ),
        (
            "a same-size edit",
            Box::new(|dir: &Path| write(dir, "Shop1/Probe.nvs", &probe("43", ""))),
        ),
        (
            "a new file that shadows an autoloaded class",
            Box::new(|dir: &Path| {
                write(dir, "Over/Probe.nvs", &probe("7", ""));
            }),
        ),
        (
            "a new file in a scanned folder",
            Box::new(|dir: &Path| {
                write(
                    dir,
                    "Shop2/Unused.nvs",
                    "<?nvs\nnamespace Shop2;\n\nclass Unused\n{\n}\n",
                );
            }),
        ),
        (
            "a method added to a scanned class",
            Box::new(|dir: &Path| {
                write(
                    dir,
                    "Shop2/Unused.nvs",
                    "<?nvs\nnamespace Shop2;\n\nclass Unused\n{\n    public function tag(): int\n    \
                     {\n        return 1;\n    }\n}\n",
                );
            }),
        ),
        (
            "a deleted file",
            Box::new(|dir: &Path| {
                fs::remove_file(dir.join("Over/Probe.nvs")).expect("the shadowing file is removed");
            }),
        ),
        (
            "an `nvs.toml` change",
            Box::new(|dir: &Path| {
                write(
                    dir,
                    "nvs.toml",
                    &CONFIG.replace("revalidate_freq = \"1h\"", "revalidate_freq = \"2h\""),
                );
            }),
        ),
        (
            "a `package.toml` grant",
            Box::new(|dir: &Path| {
                write(dir, "package.toml", "[grants]\n'Shop3\\*' = []\n");
            }),
        ),
        (
            "a `package.toml` grant change",
            Box::new(|dir: &Path| {
                write(dir, "package.toml", "[grants]\n'Shop3\\*' = [\"env\"]\n");
            }),
        ),
        (
            "another extension set",
            Box::new(move |dir: &Path| {
                fs::copy(ledger.join("ledger.nvsx"), dir.join("shop.nvsx"))
                    .expect("the extension fixture is copied");
                let pin = fs::read_to_string(ledger.join("ledger.sha256"))
                    .expect("the fixture's pin is read");
                write(
                    dir,
                    "nvs.toml",
                    &format!(
                        "{CONFIG}\n[[extension]]\npath = 'shop.nvsx'\nsha256 = \"{}\"\n",
                        pin.trim()
                    ),
                );
            }),
        ),
    ]
}

/// After each kind of change, the next run misses the manifest and reports what a run with an
/// empty data folder reports, and the run after it hits again and reports the same.
///
/// The entry counts the classes of `Shop2` that have a `tag` method, so the program scans its
/// `routes` and `commands` folders and reads every class it lists. A folder only lists its
/// files where a program asks for a scan, and a new file in a folder nothing scans changes no
/// program. A method added to a listed class changes the count (`rule:programs/classes`).
#[test]
fn every_kind_of_change_misses_the_whole_hit() {
    let dir = tree("changes");
    let entry = fs::read_to_string(dir.join("app.nvs")).expect("the entry is read");
    write(
        &dir,
        "app.nvs",
        &format!(
            "{entry}echo Core\\Arr::count(Core\\Program::classes({{ inNamespace: 'Shop2', \
             hasMethod: 'tag' }})), \"\\n\";\n"
        ),
    );
    let data = nvs_repo::scratch_private("whole-changes");
    let args = ["run", "--count", "app.nvs"];
    passes(&dir, &data, &args);
    hit(&passes(&dir, &data, &args), "before any change");
    for (kind, change) in changes() {
        change(&dir);
        let missed = nvs(&dir, &data, &args);
        assert_ne!(
            field(&missed, "whole").as_deref(),
            Some("hit"),
            "after {kind}: {}",
            String::from_utf8_lossy(&missed.stderr)
        );
        let cold = cold_run(&dir);
        assert_eq!(
            (
                missed.status.code(),
                String::from_utf8_lossy(&missed.stdout).into_owned()
            ),
            (cold.0, cold.1.clone()),
            "the miss after {kind}"
        );
        let again = report(&nvs(&dir, &data, &["run", "app.nvs"]));
        assert_eq!(again, cold, "the run after the miss after {kind}");
    }
    drop(fs::remove_dir_all(&dir));
}

/// A run that hits the manifest prints the warnings of the check exactly as a cold run prints
/// them.
#[test]
fn a_whole_hit_prints_the_warnings_a_cold_run_prints() {
    let dir = tree("warnings");
    write(
        &dir,
        "Shop1/Probe.nvs",
        &probe(
            "41",
            "    /// Adds one entry.\n    ///\n    /// @param $amount the amount to add\n    \
             public static function add(int $amount, string $note): int\n    {\n        \
             return $amount;\n    }\n\n",
        ),
    );
    let cold = cold_run(&dir);
    assert!(cold.2.contains("warning["), "the program warns: {}", cold.2);
    let data = nvs_repo::scratch_private("whole-warnings");
    passes(&dir, &data, &["run", "app.nvs"]);
    hit(
        &passes(&dir, &data, &["run", "--count", "app.nvs"]),
        "a warm run that warns",
    );
    assert_eq!(
        report(&nvs(&dir, &data, &["run", "app.nvs"])),
        cold,
        "the warnings of a whole hit"
    );
    drop(fs::remove_dir_all(&dir));
}

/// An error the program throws after a whole hit names the file, the line and the source text a
/// cold run names: the hit's source map is the text the manifest's check read and hashed.
#[test]
fn a_runtime_error_after_a_whole_hit_renders_as_after_a_cold_run() {
    let dir = tree("thrown");
    write(
        &dir,
        "Shop1/Probe.nvs",
        &probe("41", "")
            .replacen(
                "        return 41;",
                "        throw new RuntimeError('the probe failed');",
                1,
            )
            .replacen(
                "namespace Shop1;\n",
                "namespace Shop1;\n\nuse RuntimeError;\n",
                1,
            ),
    );
    let cold = cold_run(&dir);
    assert_ne!(cold.0, Some(0), "the program fails: {}", cold.2);
    assert!(
        cold.2.contains("Probe.nvs"),
        "the error names the file: {}",
        cold.2
    );
    let data = nvs_repo::scratch_private("whole-thrown");
    nvs(&dir, &data, &["run", "app.nvs"]);
    hit(
        &nvs(&dir, &data, &["run", "--count", "app.nvs"]),
        "a warm run that throws",
    );
    assert_eq!(
        report(&nvs(&dir, &data, &["run", "app.nvs"])),
        cold,
        "the error after a whole hit"
    );
    drop(fs::remove_dir_all(&dir));
}

/// Every file under `dir` whose payload is a manifest.
fn manifests(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.map_while(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            manifests(&path, found);
        } else if fs::read(&path)
            .is_ok_and(|bytes| bytes.get(HEADER..HEADER + 4) == Some(&MANIFEST[..]))
        {
            found.push(path);
        }
    }
}

/// One way to damage a manifest: a name, and what it does to the file's bytes.
type Damage = (&'static str, fn(&mut Vec<u8>));

/// A manifest whose checksum fails, one that is cut short and one whose header names another
/// environment are each a miss, and the run reports what a cold run reports.
#[test]
fn a_bad_manifest_is_a_miss() {
    let dir = tree("bad");
    let data = nvs_repo::scratch_private("whole-bad");
    let args = ["run", "--count", "app.nvs"];
    passes(&dir, &data, &args);
    let cold = cold_run(&dir);
    let damages: [Damage; 3] = [
        ("a failed checksum", |bytes| {
            let last = bytes.len() - 1;
            bytes[last] ^= 0xff;
        }),
        ("a cut payload", |bytes| bytes.truncate(bytes.len() / 2)),
        ("another environment", |bytes| bytes[6] ^= 0xff),
    ];
    for (kind, damage) in damages {
        let mut found = Vec::new();
        manifests(&data.join("cache"), &mut found);
        assert_eq!(found.len(), 1, "one manifest for one run: {found:?}");
        let mut bytes = fs::read(&found[0]).expect("the manifest is read");
        damage(&mut bytes);
        fs::write(&found[0], bytes).expect("the manifest is written back");
        let missed = nvs(&dir, &data, &args);
        assert_eq!(
            field(&missed, "whole").as_deref(),
            Some("miss"),
            "{kind}: {}",
            String::from_utf8_lossy(&missed.stderr)
        );
        assert_eq!(missed.stdout, cold.1.as_bytes(), "the run after {kind}");
    }
    drop(fs::remove_dir_all(&dir));
}
