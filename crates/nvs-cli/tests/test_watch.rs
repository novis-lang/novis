//! `rule:testing/watch-reruns-on-an-edit`, from outside the process: the built `nvs test --watch`
//! over a program in a directory of its own, an edit to that directory, and what the next pass
//! prints.
//!
//! Every claim is a count the run prints, never a clock (`rule:programs/less-work-is-taken`). A
//! pass prints `Checked <n> of <m> files.` once its compile ends, which is the change graph's
//! count of the files whose bodies it checked. A case waits on a line of the output, or on a file
//! a Novis test wrote, and [`BOUND`] only turns a missing line into a failure.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nvs_test::serve::POLL;
use parking_lot::Mutex;

/// How long one line has to arrive before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// The background check every case runs under: it compares contents, looks every 100 ms, and
/// reports a change at once.
const QUICK: &str =
    "[opcache]\nvalidate = \"hash\"\nrevalidate_freq = \"100ms\"\nsettle = \"0s\"\n";

/// The library a program's test reads. `Shop::word` returns `word`.
fn shop(word: &str) -> String {
    format!(
        "<?nvs\nclass Shop {{\n    public static function word(): string {{\n        return '{word}';\n    }}\n}}\n"
    )
}

/// The library's second file. `Blog::title` returns `title`.
fn blog(title: &str) -> String {
    format!(
        "<?nvs\nclass Blog {{\n    public static function title(): string {{\n        return '{title}';\n    }}\n}}\n"
    )
}

/// A test program over `shop.nvs` and `blog.nvs`. Each test passes while the two libraries
/// return `one` and `post`.
const TESTS: &str = "<?nvs\nuse Core\\Test;\nrequire './shop.nvs';\nrequire './blog.nvs';\n\n\
final class LibraryTest\n{\n    #[Test]\n    public function itGivesTheWord(): void\n    {\n        \
Test::assertSame('one', Shop::word());\n    }\n\n    #[Test]\n    public function itGivesTheTitle(): void\n    {\n        \
Test::assertSame('post', Blog::title());\n    }\n}\n";

/// A running `nvs test tests.nvs --watch` in a directory of its own. Dropping it kills the
/// process, and the scratch folders go with it.
struct Watching {
    child: Child,
    dir: nvs_repo::Scratch,
    /// The data folder the watch's store is in.
    data: nvs_repo::Scratch,
    out: Arc<Mutex<String>>,
    /// Everything the run printed on its standard error: `--count`'s lines and the diagnostics.
    err: Arc<Mutex<String>>,
}

/// A buffer a thread fills with everything `stream` gives until it ends.
fn drain(mut stream: impl Read + Send + 'static) -> Arc<Mutex<String>> {
    let out = Arc::new(Mutex::new(String::new()));
    let filled = Arc::clone(&out);
    thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(read) = stream.read(&mut chunk) {
            if read == 0 {
                break;
            }
            filled
                .lock()
                .push_str(&String::from_utf8_lossy(&chunk[..read]));
        }
    });
    out
}

impl Watching {
    /// Writes `files` and `config` as `nvs.toml` into a fresh directory named for `case`, and
    /// starts the watch over `tests.nvs` with `args` after `--watch`.
    fn start(case: &str, config: &str, files: &[(&str, &str)], args: &[&str]) -> Self {
        let dir = nvs_repo::scratch(case);
        write_file(&dir.join("nvs.toml"), config);
        for (name, text) in files {
            write_file(&dir.join(name), text);
        }
        let data = nvs_repo::scratch_private("nvsdata");
        let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(&*data)
            .args(["test", "tests.nvs", "--watch"])
            .args(args)
            .current_dir(&*dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("`nvs test --watch` starts");
        let out = drain(child.stdout.take().expect("stdout is piped"));
        let err = drain(child.stderr.take().expect("stderr is piped"));
        Self {
            child,
            dir,
            data,
            out,
            err,
        }
    }

    /// Every `compile:` line the run printed on its standard error, once there are at least
    /// `times` of them. Standard error is a pipe of its own, so it may arrive after standard
    /// output.
    fn compile_lines(&self, times: usize) -> Vec<String> {
        let started = Instant::now();
        loop {
            let lines: Vec<String> = self
                .err
                .lock()
                .lines()
                .filter(|line| line.starts_with("compile: "))
                .map(str::to_owned)
                .collect();
            if lines.len() >= times {
                return lines;
            }
            assert!(
                started.elapsed() <= BOUND,
                "the run did not print {times} `compile:` lines within {BOUND:?}: {lines:?}"
            );
            thread::sleep(POLL);
        }
    }

    /// Everything the run printed so far.
    fn said(&self) -> String {
        self.out.lock().clone()
    }

    /// Waits until the output has `text` at least `times` times, and returns the output.
    fn awaits(&self, text: &str, times: usize) -> String {
        let started = Instant::now();
        loop {
            let said = self.said();
            if said.matches(text).count() >= times {
                return said;
            }
            assert!(
                started.elapsed() <= BOUND,
                "the run did not print `{text}` {times} times within {BOUND:?}; it printed:\n{said}"
            );
            thread::sleep(POLL);
        }
    }

    /// Writes `text` to `name` in the program's directory.
    fn write(&self, name: &str, text: &str) {
        write_file(&self.dir.join(name), text);
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn write_file(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap_or_else(|error| {
        panic!("`{}` could not be written: {error}", path.display());
    });
}

/// Waits until the file at `path` exists.
fn await_file(path: &Path, watching: &Watching) {
    let started = Instant::now();
    while !path.exists() {
        assert!(
            started.elapsed() <= BOUND,
            "`{}` did not appear within {BOUND:?}; the run printed:\n{}",
            path.display(),
            watching.said()
        );
        thread::sleep(POLL);
    }
}

/// The line a pass prints once the tests that started have finished and the next pass begins.
const CHANGED: &str = "A file changed, so the tests run again.";

/// A change to a file the program does not read starts no pass. A change to one it reads starts
/// one, which checks that file alone and reports what the new text returns.
#[test]
fn a_watched_run_reruns_only_the_tests_whose_program_read_the_change() {
    let watching = Watching::start(
        "test-watch-selects",
        QUICK,
        &[
            ("tests.nvs", TESTS),
            ("shop.nvs", &shop("one")),
            ("blog.nvs", &blog("post")),
            ("notes.nvs", "<?nvs\necho 'notes';\n"),
        ],
        &[],
    );
    watching.awaits("Checked 3 of 3 files.", 1);
    watching.awaits("0 failed, 2 passed", 1);
    watching.awaits("Waiting for a file to change.", 1);

    // `notes.nvs` sits beside the program and is not required by it, so it is not watched.
    // It is written first, and the edit the program reads after it.
    watching.write("notes.nvs", "<?nvs\necho 'changed notes';\n");
    watching.write("shop.nvs", &shop("two"));
    let said = watching.awaits("Waiting for a file to change.", 2);
    assert_eq!(
        said.matches(CHANGED).count(),
        1,
        "two writes, one of a file the program reads, start one pass:\n{said}"
    );
    assert!(
        said.contains("Checked 1 of 3 files."),
        "the pass checks the one file that changed, and neither file that did not:\n{said}"
    );
    assert!(
        said.contains("1 failed, 1 passed"),
        "the pass runs with the library's new text:\n{said}"
    );
}

/// A change while the tests run stops the run at the next test. The test that is running
/// finishes, every later test is reported as not run, and the next pass starts at once.
#[test]
fn a_change_during_a_watched_run_stops_it_and_starts_the_next() {
    let signals = nvs_repo::scratch("test-watch-signals");
    let signals: PathBuf = nvs_config::trust::canonical(&signals).expect("the folder is there");
    let folder = signals.to_string_lossy();
    let config = format!(
        "{QUICK}\n[capabilities.fs]\nread = ['{folder}']\nwrite = ['{folder}']\n\n[io]\ntemp_root = '{folder}'\n"
    );
    // The first test writes `started`, then waits until `go` exists. The second test runs
    // after it, and writes `later`.
    let tests = "<?nvs\nuse Core\\Config;\nuse Core\\IO;\nuse Core\\Path;\nuse Core\\Test;\n\n\
final class SlowTest\n{\n    #[Test]\n    public function itWaitsForTheSignal(): void\n    {\n        \
string $folder = Config::get('io.temp_root') ?? '';\n        \
IO::write(Path::join($folder, 'started'), 'yes');\n        \
while (!IO::exists(Path::join($folder, 'go'))) {\n            Core\\Time::sleep(10ms);\n        }\n        \
Test::assertTrue(true);\n    }\n\n    #[Test]\n    public function itRunsLater(): void\n    {\n        \
string $folder = Config::get('io.temp_root') ?? '';\n        \
IO::write(Path::join($folder, 'later'), 'yes');\n        \
Test::assertTrue(true);\n    }\n}\n";
    let watching = Watching::start(
        "test-watch-stops",
        &config,
        &[("tests.nvs", tests)],
        &["--jobs", "1"],
    );
    await_file(&signals.join("started"), &watching);
    // The edit adds a comment to the program while its first test runs.
    watching.write("tests.nvs", &format!("{tests}// edited\n"));
    watching.awaits(CHANGED, 1);
    write_file(&signals.join("go"), "yes");

    let said = watching.awaits("Checked 1 of 1 file.", 2);
    let first = said
        .split("Checked 1 of 1 file.")
        .nth(1)
        .expect("the first pass's output");
    assert!(
        first.contains("0 failed, 1 passed, 0 skipped, 0 flaky, 1 not run"),
        "the test that was running finishes, and the later test does not start:\n{said}"
    );
    // No other file changed, so the second pass started because of the first change.
    let said = watching.awaits("0 failed, 2 passed", 1);
    assert!(
        signals.join("later").exists(),
        "the next pass runs every test:\n{said}"
    );
}

/// The value of the count `name` on a `compile:` line, which must have it.
fn counted(line: &str, name: &str) -> usize {
    line.split(' ')
        .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("a `{name}` count on the line: {line}"))
}

/// Under `--count`, each pass prints one `compile:` line with the files it lowered and placed and
/// the functions it compiled, reused and emitted. The first pass lowers every file. The pass after
/// one body edit keeps the last pass's lowering and code, so it lowers, emits and places only the
/// edited file.
#[test]
fn a_watched_pass_after_a_body_edit_lowers_and_emits_one_file() {
    let watching = Watching::start(
        "test-watch-counts",
        QUICK,
        &[
            ("tests.nvs", TESTS),
            ("shop.nvs", &shop("one")),
            ("blog.nvs", &blog("post")),
        ],
        &["--count"],
    );
    watching.awaits("Waiting for a file to change.", 1);
    watching.write("shop.nvs", &shop("two"));
    watching.awaits("Waiting for a file to change.", 2);
    let lines = watching.compile_lines(2);
    assert_eq!(lines.len(), 2, "one line per pass: {lines:?}");
    let (first, second) = (&lines[0], &lines[1]);
    assert_eq!(
        counted(first, "lowered"),
        3,
        "the first pass lowers all three files: {first}"
    );
    assert!(counted(first, "emitted") > 0, "{first}");
    assert_eq!(
        counted(second, "lowered"),
        1,
        "the pass after the edit lowers `shop.nvs` alone: {second}"
    );
    assert_eq!(
        counted(second, "placed_files"),
        1,
        "the pass places `shop.nvs`'s code alone: {second}"
    );
    assert_eq!(
        counted(second, "emitted"),
        1,
        "the pass emits `Shop::word` alone: {first}\n{second}"
    );
    // `Shop::word` is the only function placed again, and it was compiled. The other files'
    // code is shared whole, so no function counts as reused.
    assert_eq!(
        counted(second, "reused"),
        0,
        "the pass reuses no function one by one: {second}"
    );
}

/// A watched pass writes the program's manifest under the kind `test`. An `nvs test` of the same
/// unchanged tree afterwards starts from it, and checks, lowers and emits no file.
#[test]
fn a_test_run_after_a_watched_run_checks_no_file() {
    let watching = Watching::start(
        "test-watch-then-test",
        QUICK,
        &[
            ("tests.nvs", TESTS),
            ("shop.nvs", &shop("one")),
            ("blog.nvs", &blog("post")),
        ],
        &[],
    );
    watching.awaits("Waiting for a file to change.", 1);
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*watching.data)
        .args(["test", "tests.nvs", "--count"])
        .current_dir(&*watching.dir)
        .stdin(Stdio::null())
        .output()
        .expect("`nvs test` runs");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(0), "{said}");
    let line = said
        .lines()
        .find(|line| line.starts_with("compile: "))
        .unwrap_or_else(|| panic!("a `compile:` line: {said}"));
    assert!(
        line.starts_with("compile: whole=hit"),
        "the run starts from the watch's manifest: {line}"
    );
    assert_eq!(counted(line, "checked"), 0, "{line}");
    assert_eq!(counted(line, "lowered"), 0, "{line}");
    assert_eq!(counted(line, "emitted"), 0, "{line}");
}

/// Each pass checks the files whose text changed and nothing else: two body edits in one write
/// check two of the program's three files.
#[test]
fn a_watched_run_checks_each_changed_file_once() {
    let watching = Watching::start(
        "test-watch-checks",
        QUICK,
        &[
            ("tests.nvs", TESTS),
            ("shop.nvs", &shop("one")),
            ("blog.nvs", &blog("post")),
        ],
        &[],
    );
    watching.awaits("Waiting for a file to change.", 1);
    watching.write("shop.nvs", &shop("two"));
    watching.write("blog.nvs", &blog("page"));
    // The pass that read both new texts fails both tests.
    let said = watching.awaits("2 failed, 0 passed", 1);
    let changes = said.matches(CHANGED).count();
    let checked: usize = said
        .lines()
        .filter_map(|line| line.strip_prefix("Checked "))
        .skip(1)
        .filter_map(|rest| rest.split(' ').next()?.parse::<usize>().ok())
        .sum();
    // The two writes may reach one pass or two. Either way each file is checked once.
    assert_eq!(
        checked, 2,
        "{changes} pass(es) after the edits check each edited file once:\n{said}"
    );
}
