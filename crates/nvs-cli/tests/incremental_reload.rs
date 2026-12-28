//! `[opcache] incremental`, the edit state a serving process keeps between two compiles of one
//! program: each source file's checked result and each function's relocatable code.
//!
//! The directive's startup default follows the mode, as `settle`'s does
//! (`rule:config/a-startup-default-is-never-flipped`), and it is `System`-class, so no request can
//! make a server keep memory or free it. The counts a reload does with it on are the
//! `program reloaded` record's, and every claim here is a count, never a clock
//! (`rule:programs/less-work-is-taken`).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nvs_test::serve::{BOOT, POLL};
use parking_lot::Mutex;

/// How long one record has to arrive before the case fails.
const BOUND: Duration = Duration::from_secs(60);

/// The `[opcache]` and `[server]` lines of every serving case: only `nvs reload` starts a
/// check, because the timed one runs once an hour.
const HOURLY: &str = "[opcache]\nvalidate = \"hash\"\nrevalidate_freq = \"1h\"\nsettle = \"1m\"\n\n\
                      [server]\ndrain_timeout = \"5s\"\n";

/// Two library files and the entry that requires both. `a.nvs` and `b.nvs` read nothing of each
/// other, and only the entry calls `B::two`.
const A: &str = "<?nvs\nclass A {\n    public static function one(): string {\n        return \"one\";\n    }\n}\n";
const B: &str = "<?nvs\nclass B {\n    public static function two(): string {\n        return \"two\";\n    }\n}\n";
const APP: &str = "<?nvs\nrequire './a.nvs';\nrequire './b.nvs';\necho A::one(), B::two();\n";

/// `a.nvs` with an edit inside `A::one`'s body that moves no line.
const A_BODY: &str = "<?nvs\nclass A {\n    public static function one(): string {\n        return \"uno\";\n    }\n}\n";

/// `b.nvs` with `B::two`'s signature moved: it takes an optional parameter.
const B_SIGNATURE: &str = "<?nvs\nclass B {\n    public static function two(int $n = 0): string {\n        return \"two\";\n    }\n}\n";

/// A running `nvs serve app.nvs` over [`A`], [`B`] and [`APP`] in a directory of its own. Dropping
/// it kills the process and removes the directory.
struct Served {
    child: Child,
    dir: PathBuf,
    addr: String,
    data: Arc<nvs_repo::Scratch>,
    stderr: Arc<Mutex<String>>,
}

impl Served {
    /// Starts the server over [`A`], [`B`] and [`APP`] in a fresh directory named for `case`,
    /// with `config` as its `nvs.toml`, and waits until it listens.
    fn start(case: &str, config: &str) -> Self {
        let files = [("a.nvs", A), ("b.nvs", B), ("app.nvs", APP)]
            .map(|(name, text)| (name.to_owned(), text.to_owned()));
        Self::start_over(case, config, &files)
    }

    /// Starts the server over `files`, each a name and its text, whose entry is `app.nvs`.
    fn start_over(case: &str, config: &str, files: &[(String, String)]) -> Self {
        Self::start_with(case, config, files, &[])
    }

    /// [`Self::start_over`], with `env` added to the server's environment.
    fn start_with(
        case: &str,
        config: &str,
        files: &[(String, String)],
        env: &[(&str, &str)],
    ) -> Self {
        Self::start_serving(case, config, files, env, &["app.nvs"])
    }

    /// [`Self::start_over`] on the data folder `data`, which an earlier server of this case
    /// wrote, so the server starts from what that one stored.
    fn start_on(
        case: &str,
        config: &str,
        files: &[(String, String)],
        data: Arc<nvs_repo::Scratch>,
    ) -> Self {
        Self::start_in(case, config, files, &[], &["app.nvs"], data)
    }

    /// Starts `nvs serve` with `entry` as its arguments before `--listen`: the entry file, or
    /// nothing when the configuration's mount table names the entries.
    fn start_serving(
        case: &str,
        config: &str,
        files: &[(String, String)],
        env: &[(&str, &str)],
        entry: &[&str],
    ) -> Self {
        let data = Arc::new(nvs_repo::scratch_private_for_socket(
            "i",
            "run/serve-99999-1700000000000.new",
        ));
        Self::start_in(case, config, files, env, entry, data)
    }

    /// [`Self::start_serving`] with `data` as the data folder.
    fn start_in(
        case: &str,
        config: &str,
        files: &[(String, String)],
        env: &[(&str, &str)],
        entry: &[&str],
        data: Arc<nvs_repo::Scratch>,
    ) -> Self {
        let dir = scratch(case);
        for (name, text) in files {
            write_file(&dir.join(name), text);
        }
        std::fs::write(dir.join("nvs.toml"), config).expect("the case's directory takes a file");
        let mut child = Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(data.path())
            .arg("serve")
            .args(entry)
            .args(["--listen", "127.0.0.1:0"])
            .envs(env.iter().copied())
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the `nvs` binary this test was built beside starts");
        let stderr = Arc::new(Mutex::new(String::new()));
        let collected = Arc::clone(&stderr);
        let err_pipe = child.stderr.take().expect("standard error is piped");
        thread::spawn(move || {
            for line in BufReader::new(err_pipe).lines().map_while(Result::ok) {
                let mut all = collected.lock();
                all.push_str(&line);
                all.push('\n');
            }
        });
        let out_pipe = child.stdout.take().expect("standard output is piped");
        let (sent, listening) = crossbeam_channel::unbounded();
        thread::spawn(move || {
            for line in BufReader::new(out_pipe).lines().map_while(Result::ok) {
                if let Some(rest) = line.strip_prefix("listening on http://") {
                    let addr = rest.split_whitespace().next().unwrap_or_default();
                    let _ = sent.send(addr.to_owned());
                }
            }
        });
        let mut served = Self {
            child,
            dir,
            addr: String::new(),
            data,
            stderr,
        };
        match listening.recv_timeout(BOOT) {
            Ok(addr) => served.addr = addr,
            Err(_) => panic!(
                "`nvs serve` did not start listening within {BOOT:?}: {}",
                served.said()
            ),
        }
        served
    }

    /// The body of a `GET /`, which must answer `200`.
    fn get(&self) -> String {
        self.get_at("/")
    }

    /// The body of a `GET` of `path`, which must answer `200`.
    fn get_at(&self, path: &str) -> String {
        let mut stream =
            TcpStream::connect(&self.addr).unwrap_or_else(|error| panic!("{}: {error}", self.addr));
        stream
            .set_read_timeout(Some(BOUND))
            .expect("a read timeout is set");
        write!(stream, "GET {path} HTTP/1.0\r\nHost: localhost\r\n\r\n")
            .expect("the request is sent");
        let mut answer = String::new();
        stream
            .read_to_string(&mut answer)
            .expect("the answer is read");
        assert!(
            answer.starts_with("HTTP/1.0 200") || answer.starts_with("HTTP/1.1 200"),
            "not a `200`: {answer}\nthe server wrote: {}",
            self.said()
        );
        answer
            .split_once("\r\n\r\n")
            .map_or("", |(_, body)| body)
            .to_owned()
    }

    /// Starts `nvs reload` against this server, without waiting for it.
    fn reload(&self) -> Child {
        Command::new(env!("CARGO_BIN_EXE_nvs"))
            .arg("--data")
            .arg(self.data.path())
            .arg("reload")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the `nvs` binary this test was built beside starts")
    }

    /// Waits for `reload` to end, which must be with `0`.
    fn reloaded(&self, reload: Child) {
        let ran = reload
            .wait_with_output()
            .expect("`nvs reload` is waited for");
        assert_eq!(
            ran.status.code(),
            Some(0),
            "`nvs reload` printed {}{}\nthe server wrote: {}",
            String::from_utf8_lossy(&ran.stdout),
            String::from_utf8_lossy(&ran.stderr),
            self.said()
        );
    }

    /// Waits until there are more than `before` `program reloaded` records, and returns the
    /// last one.
    fn record_after(&self, before: usize) -> String {
        let started = Instant::now();
        loop {
            let records = self.records();
            if records.len() > before {
                return records.last().cloned().unwrap_or_default();
            }
            assert!(
                started.elapsed() < BOUND,
                "no `program reloaded` record within {BOUND:?}: {}",
                self.said()
            );
            thread::sleep(POLL);
        }
    }

    /// What the server has written to standard error so far.
    fn said(&self) -> String {
        self.stderr.lock().clone()
    }

    /// Replaces `name` in the served directory with `text`, runs `nvs reload`, and returns the
    /// `program reloaded` record it caused: the last one, because its check is the last to end.
    fn edit_and_reload(&self, name: &str, text: &str) -> String {
        let before = self.records().len();
        write_file(&self.dir.join(name), text);
        self.reloaded(self.reload());
        self.record_after(before)
    }

    /// Waits until the server has written more than `before` `program stored` lines: the
    /// store writes of a compile are made.
    fn stored_after(&self, before: usize) {
        let started = Instant::now();
        while self.said().matches("program stored").count() <= before {
            assert!(
                started.elapsed() < BOUND,
                "no `program stored` record within {BOUND:?}: {}",
                self.said()
            );
            thread::sleep(POLL);
        }
    }

    /// Every `program reloaded` line so far.
    fn records(&self) -> Vec<String> {
        self.said()
            .lines()
            .filter(|line| line.contains("program reloaded"))
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Writes `text` to `path` in one rename, so the server never reads half a file.
fn write_file(path: &Path, text: &str) {
    let name = path.file_name().expect("the path names a file");
    std::fs::create_dir_all(path.parent().expect("a file has a directory"))
        .expect("the case's directory takes a folder");
    let temp = path.with_file_name(format!(".{}.tmp", name.to_string_lossy()));
    std::fs::write(&temp, text).expect("the case's directory takes a file");
    std::fs::rename(&temp, path).expect("the case's file is replaced");
}

/// The count `field` of a `program reloaded` record, written as `field=N` or `"field":N`.
fn count(record: &str, field: &str) -> usize {
    [format!("{field}="), format!("\"{field}\":")]
        .iter()
        .find_map(|at| {
            let rest = &record[record.find(at.as_str())? + at.len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .unwrap_or_else(|| panic!("the record has no `{field}` count: {record}"))
}

/// A server that keeps the edit state, with its log in JSON, which carries a record's counts.
///
/// It starts in production with `incremental` on, so it has no file watcher and only
/// `nvs reload` starts a check. A development server also watches its files, and a watch event
/// that arrives after the reload's check began stops that check. The next check then reuses
/// what the stopped one checked, and its record counts less work than the edit did. macOS
/// delivers its events late enough for that to happen.
fn keeping() -> String {
    let hourly = HOURLY.replace("[opcache]\n", "[opcache]\nincremental = true\n");
    format!("[mode]\ndefault = \"production\"\n\n[log]\nformat = \"json\"\n\n{hourly}")
}

/// An empty directory of this case's own under `CARGO_TARGET_TMPDIR`.
fn scratch(case: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("incremental-reload-{case}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).expect("the case's directory is created");
    dir
}

/// The `opcache.incremental` line of `nvs config dump --origin` over `toml`, written as `dir`'s
/// `nvs.toml`, with `dir/.nvsdata` as the data folder.
fn incremental_line(dir: &Path, toml: &str) -> String {
    std::fs::write(dir.join("nvs.toml"), toml).expect("the case's directory takes a file");
    let out = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(dir.join(".nvsdata"))
        .args(["config", "dump", "--origin", "nvs.toml"])
        .current_dir(dir)
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    let stdout = String::from_utf8(out.stdout).expect("the audit is UTF-8");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
        .lines()
        .find(|line| line.starts_with("opcache.incremental "))
        .unwrap_or_else(|| panic!("`opcache.incremental` has a row: {stdout}"))
        .trim_end()
        .to_owned()
}

/// An unwritten `incremental` is `false` in `production` and `true` in `development`, and the
/// dump names the mode that chose it. A written value wins over the mode. No request may set it,
/// and a reload applies it.
#[test]
fn incremental_startup_default_follows_the_mode() {
    use nvs_config::directive::{Apply, lookup};

    let dir = scratch("default");

    let production = incremental_line(&dir, "[mode]\ndefault = \"production\"\n");
    assert!(
        production.contains("= false ") && production.ends_with("    default (production)"),
        "production frees the edit state: {production}"
    );

    let development = incremental_line(&dir, "[mode]\ndefault = \"development\"\n");
    assert!(
        development.contains("= true ") && development.ends_with("    default (development)"),
        "development keeps the edit state: {development}"
    );

    let written = incremental_line(
        &dir,
        "[mode]\ndefault = \"development\"\n\n[opcache]\nincremental = false\n",
    );
    assert!(
        written.contains("= false ") && written.ends_with("nvs.toml"),
        "a written value wins over the mode's default: {written}"
    );

    let row = lookup("opcache.incremental").expect("`opcache.incremental` has a registry row");
    assert_eq!(row.apply, Apply::Reload, "a reload applies it");
    assert_eq!(
        nvs_config::settable::how("opcache.incremental"),
        None,
        "it is `System`: no request may set it"
    );

    drop(std::fs::remove_dir_all(&dir));
}

/// An edit inside one method's body checks the one file it is in and compiles the one function
/// it moved. The entry, which calls that method, is not checked again.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_reload_checks_one_file_and_compiles_one_function() {
    let served = Served::start("body", &keeping());
    let record = served.edit_and_reload("a.nvs", A_BODY);
    assert_eq!(
        count(&record, "checked"),
        1,
        "the record: {record}\nthe server wrote: {}",
        served.said()
    );
    assert_eq!(count(&record, "compiled"), 1, "the record: {record}");
}

/// A signature edit checks its own file and the file that calls the method, and not the file
/// that reads nothing of it.
// covers: tools:server/nvs-reload
#[test]
fn a_signature_edit_rechecks_the_files_that_use_it() {
    let served = Served::start("signature", &keeping());
    let record = served.edit_and_reload("b.nvs", B_SIGNATURE);
    assert_eq!(
        count(&record, "checked"),
        2,
        "`b.nvs` and the entry that calls `B::two`: {record}"
    );
}

/// The entry over [`A`] and [`B`] whose calls run on a task's context: `A::one` in a
/// `Core\Task::all` field and `B::two` in a `Core\Html::later` slot.
const TASKS: &str = "<?nvs\nrequire './a.nvs';\nrequire './b.nvs';\n\
                     var $parts = Core\\Task::all({ one: fn(): string => A::one() });\n\
                     Core\\Html\\Markup $slot = Core\\Html::later(fn(): Core\\Html\\Markup => html`<?= B::two() ?>`);\n\
                     echo $parts->one, $slot;\n";

/// A command-line entry over [`A`] whose one call into the program runs in a `Core\Task::all`
/// field.
const RUN_TASK: &str = "<?nvs\nrequire './a.nvs';\n\
                        var $parts = Core\\Task::all({ one: fn(): string => A::one() });\n\
                        echo $parts->one;\n";

/// Code placed per source file loads every call's address from the program version's call
/// table, and a task, a `later` slot and after-response work each run on a context of their
/// own. Each of them reads the request's table, so the page answers rather than the worker
/// faulting at its first call.
// covers: tools:server/nvs-serve
#[test]
fn a_task_and_a_later_slot_call_through_the_call_table() {
    let files = [("a.nvs", A), ("b.nvs", B), ("app.nvs", TASKS)]
        .map(|(name, text)| (name.to_owned(), text.to_owned()));
    let served = Served::start_over("tasks", &keeping(), &files);
    assert_eq!(
        served.get(),
        "onetwo",
        "the server wrote: {}",
        served.said()
    );
}

/// `NOVIS_PLACE_PER_FILE` places a run's unit per source file, as [`keeping`] places a server's,
/// so `nvs run` calls through the call table too. One conformance pass sets it, and this is the
/// proof that the switch reaches the placement: a task's call into the program runs on a context
/// of its own, which faults at its first call when it has no table.
// covers: tools:server/nvs-serve
#[test]
fn a_run_placed_per_file_calls_through_the_call_table_in_a_task() {
    let dir = scratch("run-per-file");
    for (name, text) in [("a.nvs", A), ("app.nvs", RUN_TASK)] {
        write_file(&dir.join(name), text);
    }
    let data = nvs_repo::scratch_private("nvsdata");
    let ran = Command::new(env!("CARGO_BIN_EXE_nvs"))
        .arg("--data")
        .arg(&*data)
        .args(["run", "app.nvs"])
        .env("NOVIS_PLACE_PER_FILE", "1")
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .expect("the `nvs` binary this test was built beside runs");
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "one",
        "the run ended with {} and wrote: {}",
        ran.status,
        String::from_utf8_lossy(&ran.stderr)
    );
    drop(std::fs::remove_dir_all(&dir));
}

/// The kept graph holds what the next reload reads, and nothing an editor alone reads: no file
/// keeps its trivia or syntax index. Every reload lowers every file, so each file's statements
/// and checked output stay, and an unchanged file is not checked again.
// covers: tools:server/nvs-reload
#[test]
fn a_server_keeps_no_trivia_or_syntax_index_of_any_file() {
    let served = Served::start("lean", &keeping());
    let record = served.edit_and_reload("a.nvs", A_BODY);
    assert_eq!(count(&record, "editing"), 0, "the record: {record}");
    assert_eq!(count(&record, "checked"), 1, "the record: {record}");
}

/// Two programs, each mounted with its own entry, that require one library of [`A`] and [`B`].
fn two_programs() -> (String, Vec<(String, String)>) {
    let entry =
        "<?nvs\nrequire '../lib/a.nvs';\nrequire '../lib/b.nvs';\necho A::one(), B::two();\n";
    let config = String::from(
        "[mode]\ndefault = \"production\"\n\n[log]\nformat = \"json\"\n\n\
         [opcache]\nincremental = true\nvalidate = \"hash\"\nrevalidate_freq = \"1h\"\nsettle = \"1m\"\n\n\
         [server]\nroot = \".\"\ndrain_timeout = \"5s\"\n\n\
         [[server.mount]]\nprefix = \"/one\"\nentry = \"one/index.nvs\"\n\n\
         [[server.mount]]\nprefix = \"/two\"\nentry = \"two/index.nvs\"\n",
    );
    let files = [
        ("lib/a.nvs", A),
        ("lib/b.nvs", B),
        ("one/index.nvs", entry),
        ("two/index.nvs", entry),
    ]
    .map(|(name, text)| (name.to_owned(), text.to_owned()))
    .to_vec();
    (config, files)
}

/// Two programs that read one library check a changed library file once per reload, not once
/// per program. A body edit checks `a.nvs` alone. A signature edit of `B::two` checks `b.nvs`
/// once and each entry that calls it once.
// covers: tools:server/nvs-reload
#[test]
fn two_programs_over_one_library_check_each_changed_library_file_once_per_reload() {
    let (config, files) = two_programs();
    let served = Served::start_serving("two-programs", &config, &files, &[], &[]);
    // The checks of one reload, summed over the record each program's compile writes.
    let checked = |name: &str, text: &str| {
        let before = served.records().len();
        write_file(&served.dir.join(name), text);
        served.reloaded(served.reload());
        let started = Instant::now();
        while served.records().len() < before + 2 {
            assert!(
                started.elapsed() < BOUND,
                "no record from each program within {BOUND:?}: {}",
                served.said()
            );
            thread::sleep(POLL);
        }
        served.records()[before..]
            .iter()
            .map(|record| count(record, "checked"))
            .sum::<usize>()
    };
    assert_eq!(
        checked("lib/a.nvs", A_BODY),
        1,
        "a body edit checks `a.nvs` once: {}",
        served.said()
    );
    assert_eq!(
        checked("lib/b.nvs", B_SIGNATURE),
        3,
        "`b.nvs` once and each entry that calls `B::two`: {}",
        served.said()
    );
}

/// A server whose mounts are `mounts`, each a prefix and its entry, and which keeps the edit
/// state, so every mount's compile loads its files into one map.
fn mounted(mounts: &[(&str, &str)]) -> String {
    let mut config = keeping().replace("[server]\n", "[server]\nroot = \".\"\n");
    for (prefix, entry) in mounts {
        config.push_str(&format!(
            "\n[[server.mount]]\nprefix = \"{prefix}\"\nentry = \"{entry}\"\n"
        ));
    }
    config
}

/// A stored part names no file by the number one process gave it. The first server compiles
/// `/one`, which requires `blog.nvs` and then `shop.nvs`, and then `/two`, which requires them
/// the other way round, so the two library files get their numbers from `/one`. The second
/// server serves `/two` alone after an edit of its entry, so the library files get other
/// numbers, and their parts come from the store. Each `require` still runs its own file.
// covers: tools:server/nvs-serve
#[test]
fn a_stored_part_runs_the_file_it_was_lowered_from_after_a_restart() {
    let blog = "<?nvs\necho 'Blog ';\n";
    let shop = "<?nvs\necho 'Shop ';\n";
    let one = "<?nvs\nrequire '../lib/blog.nvs';\nrequire '../lib/shop.nvs';\necho 'one';\n";
    let two = "<?nvs\nrequire '../lib/shop.nvs';\nrequire '../lib/blog.nvs';\necho 'two';\n";
    let files = |two: &str| -> Vec<(String, String)> {
        [
            ("lib/blog.nvs", blog),
            ("lib/shop.nvs", shop),
            ("one/index.nvs", one),
            ("two/index.nvs", two),
        ]
        .map(|(name, text)| (name.to_owned(), text.to_owned()))
        .to_vec()
    };
    let both = mounted(&[("/one", "one/index.nvs"), ("/two", "two/index.nvs")]);
    let first = Served::start_serving("stored-names", &both, &files(two), &[], &[]);
    assert_eq!(first.get_at("/one"), "Blog Shop one");
    assert_eq!(first.get_at("/two"), "Shop Blog two");
    let data = Arc::clone(&first.data);
    drop(first);

    let alone = mounted(&[("/two", "two/index.nvs")]);
    let edited = two.replace("'two'", "'two again'");
    let second = Served::start_in("stored-names", &alone, &files(&edited), &[], &[], data);
    assert_eq!(second.get_at("/two"), "Shop Blog two again");
    let said = second.said();
    let loaded = said
        .lines()
        .find(|line| line.contains("program loaded"))
        .unwrap_or_else(|| panic!("a `program loaded` record: {said}"));
    assert_eq!(
        count(loaded, "lowered"),
        1,
        "the edited entry alone is lowered: {loaded}"
    );
}

/// A production server keeps no checked file and no function code between two compiles: with the
/// disk cache off, a body edit checks every file and compiles every function again.
// covers: tools:server/nvs-reload
#[test]
fn a_production_server_frees_the_edit_state_after_a_compile() {
    let config = format!("[mode]\ndefault = \"production\"\n\n{HOURLY}")
        .replace("[opcache]\n", "[opcache]\nfile_cache = false\n");
    let served = Served::start("production", &config);
    let record = served.edit_and_reload("a.nvs", A_BODY);
    assert_eq!(count(&record, "checked"), 3, "every file: {record}");
    assert_eq!(count(&record, "reused"), 0, "no kept code: {record}");
    assert!(count(&record, "compiled") > 1, "every function: {record}");
}

/// The record of a swap counts the files checked and the functions compiled and reused: after a
/// body edit, one function is compiled and one file is placed. `reused` counts the functions a
/// file placed anew takes from the kept code, and `a.nvs` has no other, so it is 0. `B::two`
/// and the entry stay in their kept files, which place nothing.
// covers: tools:server/nvs-reload
#[test]
fn the_reload_record_counts_compiled_and_reused_functions() {
    let served = Served::start("counts", &keeping());
    let first = served.edit_and_reload("a.nvs", A_BODY);
    assert_eq!(count(&first, "compiled"), 1, "the record: {first}");
    assert_eq!(count(&first, "reused"), 0, "the record: {first}");
    assert_eq!(count(&first, "placed_files"), 1, "`a.nvs` alone: {first}");
    // A second body edit counts the same.
    let again = served.edit_and_reload("a.nvs", &A_BODY.replace("uno", "eins"));
    assert_eq!(count(&again, "compiled"), 1, "the record: {again}");
    assert_eq!(count(&again, "reused"), 0, "the record: {again}");
    assert_eq!(count(&again, "placed_files"), 1, "`a.nvs` alone: {again}");
}

/// The record of a swap counts the back end's work: the files lowered, the functions emitted and
/// the bytes of code placed. Every function compiled was emitted first, and two body edits of
/// one function do the same work. The second edit keeps the string's length, because the string
/// is placed with its file's code.
// covers: tools:server/nvs-reload
#[test]
fn the_reload_record_counts_lowered_emitted_and_placed_work() {
    let served = Served::start("backend", &keeping());
    let first = served.edit_and_reload("a.nvs", A_BODY);
    let all = count(&first, "compiled") + count(&first, "reused");
    let work = |record: &str| {
        [
            count(record, "lowered"),
            count(record, "emitted"),
            count(record, "placed"),
        ]
    };
    let [lowered, emitted, placed] = work(&first);
    assert!(
        (1..=3).contains(&lowered),
        "at most the three files: {first}"
    );
    assert!(
        (count(&first, "compiled")..=all).contains(&emitted),
        "every function compiled is emitted, and no function twice: {first}"
    );
    assert!(placed > 0, "the edited function's code is placed: {first}");
    let again = served.edit_and_reload("a.nvs", &A_BODY.replace("uno", "une"));
    assert_eq!(
        work(&again),
        [lowered, emitted, placed],
        "the same edit does the same work: {first} then {again}"
    );
}

/// The record of a swap counts the compile's file-system, parse and store work: a body edit
/// parses its one file, the check takes a `stat` of each file of the program, and the edited
/// function's code is placed with its own file. The store writes made after the swap are on the
/// `program stored` record that follows.
// covers: tools:server/nvs-reload
#[test]
fn the_reload_record_counts_parses_stats_store_work_and_placed_files() {
    let served = Served::start("file-work", &keeping());
    let stored = served.said().matches("program stored").count();
    let record = served.edit_and_reload("a.nvs", A_BODY);
    assert_eq!(count(&record, "parsed"), 1, "the edited file: {record}");
    assert!(
        count(&record, "stat") >= 3,
        "a stat of each of the three files: {record}"
    );
    assert_eq!(
        count(&record, "placed_files"),
        1,
        "the edited file: {record}"
    );
    let _ = count(&record, "store_reads");
    let _ = count(&record, "store_writes");
    served.stored_after(stored);
    let said = served.said();
    let line = &said[said
        .rfind("program stored")
        .expect("a `program stored` record")..];
    assert!(
        count(line, "store_writes") >= 1,
        "the edited file's entry is written: {line}"
    );
}

/// A body edit lowers the one file it is in, and none of the files it did not touch.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_lowers_only_its_own_file() {
    let served = Served::start("lowered", &keeping());
    let record = served.edit_and_reload("a.nvs", A_BODY);
    assert_eq!(count(&record, "lowered"), 1, "the record: {record}");
}

/// `a.nvs` with a method that replaces a string property with what another method of its own
/// class returns for it.
const A_LENDS: &str = "<?nvs\nclass A {\n    public string $key = \"one\";\n\n    public static function one(): string {\n        return new A()->run();\n    }\n\n    public function run(): string {\n        $this->key = $this->tag($this->key);\n        return $this->key;\n    }\n\n    private function tag(string $key): string {\n        return $key;\n    }\n}\n";

/// A body edit lowers its own file when a method in it may lend a property to a method of the
/// same file. That method is lowered again and no other file calls it, so the lend is decided
/// with every caller in hand, and no other file is lowered.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_lowers_only_its_own_file_when_a_method_in_it_lends() {
    let tree = [("a.nvs", A_LENDS), ("b.nvs", B), ("app.nvs", APP)]
        .map(|(name, text)| (name.to_owned(), text.to_owned()));
    let served = Served::start_over("lends", &keeping(), &tree);
    assert_eq!(served.get(), "onetwo");
    // The second edit lowers a file whose method lent in the last link, and builds its lent body
    // again.
    for (mark, served_text) in [("!", "one!two"), ("?", "one?two")] {
        let text = A_LENDS.replace("return $key;", &format!("return $key . \"{mark}\";"));
        let record = served.edit_and_reload("a.nvs", &text);
        assert_eq!(count(&record, "lowered"), 1, "the record: {record}");
        assert_eq!(served.get(), served_text);
    }
}

/// After a reload the process holds the lowered IR of no file: what stays per file is its
/// function keys, the reads that decide them and the code. The record's `held` counts the files
/// whose IR is still in memory once the new unit serves.
// covers: tools:server/nvs-reload
#[test]
fn no_unchanged_files_ir_is_held_after_a_reload() {
    let served = Served::start("held", &keeping());
    for text in [A_BODY, &A_BODY.replace("uno", "eins")] {
        let record = served.edit_and_reload("a.nvs", text);
        assert_eq!(count(&record, "held"), 0, "the record: {record}");
    }
}

/// A reload asks the disk about no store entry: the compile knows which entries exist. It writes
/// the new entry after the swap, so the `program stored` record of the write comes after the
/// `program reloaded` record of the swap. `probed` counts the entries the compile asked the disk
/// about.
// covers: tools:server/nvs-reload
#[test]
fn a_reload_stats_no_store_entry_and_writes_after_the_swap() {
    let served = Served::start("stats", &keeping());
    let record = served.edit_and_reload("a.nvs", A_BODY);
    assert_eq!(count(&record, "probed"), 0, "the record: {record}");
    let started = Instant::now();
    loop {
        let said = served.said();
        let swapped = said.rfind("program reloaded");
        if let Some(stored) = said.rfind("program stored") {
            assert!(
                swapped.is_some_and(|swapped| swapped < stored),
                "the store is written after the swap: {said}"
            );
            let line = &said[stored..];
            assert_eq!(count(line, "written"), 1, "the edited file's entry: {line}");
            break;
        }
        assert!(
            started.elapsed() < BOUND,
            "no `program stored` record within {BOUND:?}: {said}"
        );
        thread::sleep(POLL);
    }
}

/// The first `program reloaded` record after `before` that compiled a function. A late event,
/// such as one for an editor's temporary file, may start a check that finds nothing new, and that
/// check's record does no work.
fn first_compile_after(served: &Served, before: usize) -> String {
    let mut seen = before;
    loop {
        served.record_after(seen);
        let records = served.records();
        if let Some(record) = records[seen..]
            .iter()
            .find(|record| count(record, "compiled") > 0)
        {
            return record.clone();
        }
        seen = records.len();
    }
}

/// The digest `program` of a `program reloaded` record in JSON.
fn program(record: &str) -> &str {
    let (_, rest) = record
        .split_once("\"program\":\"")
        .unwrap_or_else(|| panic!("the record has no `program`: {record}"));
    rest.split('"').next().unwrap_or_default()
}

/// The first `program reloaded` record after `before` that compiled a function or serves another
/// program than the record in front of it.
fn first_swap_after(served: &Served, before: usize) -> String {
    let mut seen = before;
    loop {
        served.record_after(seen);
        let records = served.records();
        for at in seen..records.len() {
            let moved = at == 0 || program(&records[at]) != program(&records[at - 1]);
            if moved || count(&records[at], "compiled") > 0 {
                return records[at].clone();
            }
        }
        seen = records.len();
    }
}

/// The `stat` count of the round a watched save of `c7.nvs` starts, in a program of `size` files
/// and its entry.
///
/// The first request wakes a check of every file, which can find a save made right after it and
/// then takes one more `stat` per file. So a first save is served before the measured one: the
/// check that serves it takes that wake too, and only an event starts a check from then on.
///
/// A second event of one save can stop the compile the first one started. The next round then
/// takes the finished code over and compiles nothing, so it is not the round to measure, and
/// another value is saved.
fn watched_edit_stats(case: &str, size: usize) -> usize {
    let served = Served::start_over(case, &watching("1h"), &generated_program(size));
    let _ = served.get();
    let mut compiled = (8..40).filter_map(|value| {
        let before = served.records().len();
        write_file(&served.dir.join("c7.nvs"), &generated_class(7, value));
        let record = first_swap_after(&served, before);
        (count(&record, "compiled") > 0).then_some(record)
    });
    let measured = compiled
        .nth(1)
        .expect("two of many saves are each compiled in one round");
    count(&measured, "stat")
}

/// A watched edit takes one `stat` of each file the program read, in the compare before the swap,
/// and no second pass over them: the round the event starts looks only at the paths the event
/// names before its compile. So a program with `SIZE` more files takes `SIZE` more `stat`s. The
/// difference of two sizes leaves out the probes for `package.toml`, whose number follows the
/// depth of the case's directory.
// covers: tools:server/nvs-serve
#[test]
fn a_watched_edit_stats_each_loaded_file_and_listed_directory_once() {
    let small = watched_edit_stats("stat-once-small", SIZE);
    let large = watched_edit_stats("stat-once-large", 2 * SIZE);
    assert_eq!(
        large - small,
        SIZE,
        "one stat per added file: {small} stats at {SIZE} files, {large} at {}",
        2 * SIZE
    );
}

/// A write that no event names is found by the round another file's event starts. The watcher
/// drops every event for `c3.nvs` (`NVS_TEST_WATCH_IGNORES`), and the timed check runs once an
/// hour, so only that round can serve the edit of `c3.nvs`: its compile reads the file, or its
/// compare before the swap finds the write and the same round compiles again.
// covers: tools:server/nvs-serve
#[cfg(debug_assertions)]
#[test]
fn a_write_the_watcher_missed_is_found_by_the_compare_before_the_swap() {
    let served = Served::start_with(
        "missed",
        &watching("1h"),
        &generated_program(SIZE),
        &[("NVS_TEST_WATCH_IGNORES", "c3.nvs")],
    );
    assert_eq!(served.get(), sum_with(7));
    let before = served.records().len();
    write_file(&served.dir.join("c3.nvs"), &generated_class(3, 30));
    write_file(&served.dir.join("c7.nvs"), &generated_class(7, 9));
    let record = first_compile_after(&served, before);
    assert_eq!(
        served.get(),
        (sum_with(9).parse::<usize>().expect("a sum") + 27).to_string(),
        "the round of the save of `c7.nvs` serves the missed write of `c3.nvs`: {record}"
    );
}

/// A body edit emits the one function it moved. Every other function keeps its key and its code.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_emits_one_function() {
    let served = Served::start("emitted", &keeping());
    let record = served.edit_and_reload("a.nvs", A_BODY);
    assert_eq!(count(&record, "emitted"), 1, "the record: {record}");
}

/// `a.nvs` with two methods that each divide twice, so each has a site on two lines.
const A_DIVIDES: &str = "<?nvs\nclass A {\n    public static function one(int $n = 2): string {\n        var $p = 10 / $n;\n        var $q = 20 / $n;\n        if ($p + $q > 100) {\n            return \"big\";\n        }\n        return \"one\";\n    }\n\n    public static function three(int $n = 5): string {\n        var $p = 10 / $n;\n        var $q = 20 / $n;\n        if ($p + $q > 100) {\n            return \"big\";\n        }\n        return \"three\";\n    }\n}\n";

/// [`A_DIVIDES`] with a comment line between the two divisions of `A::one`. Every line below
/// it moves down by one, `A::three`'s included.
fn a_divides_commented() -> String {
    A_DIVIDES.replacen(
        "        var $q = 20 / $n;",
        "        // The second division.\n        var $q = 20 / $n;",
        1,
    )
}

/// A server over [`A_DIVIDES`], `b.nvs` and the entry.
fn serving_divides(case: &str) -> Served {
    let tree = [("a.nvs", A_DIVIDES), ("b.nvs", B), ("app.nvs", APP)]
        .map(|(name, text)| (name.to_owned(), text.to_owned()));
    let served = Served::start_over(case, &keeping(), &tree);
    assert_eq!(served.get(), "onetwo");
    served
}

/// A comment edit lowers the one file it is in. A line moved in `a.nvs` moves no read of `b.nvs`.
// covers: tools:server/nvs-reload
#[test]
fn a_comment_edit_lowers_only_its_own_file() {
    let served = serving_divides("comment-lowered");
    let record = served.edit_and_reload("a.nvs", &a_divides_commented());
    assert_eq!(count(&record, "lowered"), 1, "the record: {record}");
    assert_eq!(served.get(), "onetwo");
}

/// A comment edit emits the one function whose lines moved inside it. `A::three` moves down by a
/// line, and its code reads its first line from the loader, so it keeps its key and its code.
// covers: tools:server/nvs-reload
#[test]
fn a_comment_edit_emits_only_the_function_that_holds_it() {
    let served = serving_divides("comment-emitted");
    let record = served.edit_and_reload("a.nvs", &a_divides_commented());
    assert_eq!(count(&record, "emitted"), 1, "the record: {record}");
    assert_eq!(served.get(), "onetwo");
}

/// `a.nvs` with a method that throws from line 13 and a method that returns where the throw
/// was: the `Throwable`'s location and its first backtrace frame.
const A_THROWS: &str = "<?nvs\nclass A {\n    public static function one(): string {\n        try {\n            A::fail();\n        } catch (Throwable $e) {\n            return $e->location . \" \" . $e->backtrace[0] . \" \";\n        }\n        return \"none\";\n    }\n\n    public static function fail(): void {\n        throw new RuntimeError(\"boom\");\n    }\n}\n";

/// After a comment line is added above `A::fail`, no function is emitted. The code of `A::fail`
/// is reused, and the location and the backtrace both name the line the `throw` is on now.
// covers: tools:server/nvs-reload
#[test]
fn a_record_after_a_comment_edit_names_the_line_it_is_on_now() {
    let tree = [("a.nvs", A_THROWS), ("b.nvs", B), ("app.nvs", APP)]
        .map(|(name, text)| (name.to_owned(), text.to_owned()));
    let served = Served::start_over("comment-line", &keeping(), &tree);
    let before = served.get();
    assert_eq!(before.matches(":13 ").count(), 2, "the answer: {before}");
    let commented = A_THROWS.replacen(
        "    public static function fail()",
        "    // Throws.\n    public static function fail()",
        1,
    );
    let record = served.edit_and_reload("a.nvs", &commented);
    assert_eq!(count(&record, "emitted"), 0, "the record: {record}");
    let after = served.get();
    assert_eq!(after.matches(":14 ").count(), 2, "the answer: {after}");
    assert!(!after.contains(":13 "), "the answer: {after}");
}

/// A signature edit emits the method itself and the functions that call it. `A::one` reads
/// nothing of `B::two`, so it is not emitted.
// covers: tools:server/nvs-reload
#[test]
fn a_signature_edit_emits_only_the_functions_that_read_it() {
    let served = Served::start("emitted-signature", &keeping());
    let record = served.edit_and_reload("b.nvs", B_SIGNATURE);
    assert_eq!(
        count(&record, "emitted"),
        2,
        "`B::two` and the entry that calls it, and not `A::one`: {record}"
    );
    assert_eq!(
        count(&record, "placed_files"),
        2,
        "`a.nvs` keeps its placed code: {record}"
    );
}

/// The classes of [`every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit`]:
/// `A` with a property its method reads, and `B`, whose method calls it.
const ORACLE_A: &str = "<?nvs\nclass A {\n    public int $n = 1;\n\n    public function one(): int {\n        return $this->n + 1;\n    }\n}\n";
const ORACLE_B: &str = "<?nvs\nclass B {\n    public static function two(A $a): int {\n        return $a->one();\n    }\n}\n";
const ORACLE_APP: &str = "<?nvs\nrequire './a.nvs';\nrequire './b.nvs';\necho B::two(new A());\n";

/// Every source-file entry under `data`'s store: the files whose payload opens with `NVSE`.
fn store_entries(data: &Path) -> std::collections::BTreeSet<String> {
    store_files(data, b"NVSE").into_keys().collect()
}

/// Each file under `data`'s store whose payload opens with `magic`, by its path under `data`,
/// with its bytes.
fn store_files(data: &Path, magic: &[u8; 4]) -> std::collections::BTreeMap<String, Vec<u8>> {
    /// The length of the store's header, before the payload.
    const HEADER: usize = 78;
    let mut found = std::collections::BTreeMap::new();
    let mut folders = vec![data.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(listed) = std::fs::read_dir(&folder) else {
            continue;
        };
        for item in listed.map_while(Result::ok) {
            let path = item.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "nvsc")
                && let Ok(bytes) = std::fs::read(&path)
                && bytes.get(HEADER..HEADER + 4) == Some(magic)
            {
                let under = path.strip_prefix(data).unwrap_or(&path);
                found.insert(under.to_string_lossy().into(), bytes);
            }
        }
    }
    found
}

/// The equivalence check of the back end's reuse. A server that keeps the edit state takes a body edit, a
/// property edit, a signature edit and a body edit of a file whose method lends a property to
/// another of its methods, and reuses every function it does not emit. A second
/// server then compiles the final tree from nothing. Each source-file entry is keyed by its
/// functions' code, so every entry the fresh compile writes must be one the reloaded server
/// wrote too. A reused function whose code differs from a fresh compile's gives its file an
/// entry the reloaded server never wrote.
// covers: tools:server/nvs-reload
#[test]
fn every_reused_function_equals_a_fresh_compile_after_every_kind_of_edit() {
    let lends = A_LENDS
        .replace("class A", "class C")
        .replace("new A()", "new C()");
    let app = ORACLE_APP
        .replace(
            "require './b.nvs';",
            "require './b.nvs';\nrequire './c.nvs';",
        )
        .replace("new A());", "new A()), C::one();");
    let tree = [
        ("a.nvs", ORACLE_A),
        ("b.nvs", ORACLE_B),
        ("c.nvs", &lends),
        ("app.nvs", &app),
    ]
    .map(|(name, text)| (name.to_owned(), text.to_owned()));
    let reloaded = Served::start_over("oracle", &keeping(), &tree);
    assert_eq!(reloaded.get(), "2one");
    let body = ORACLE_A.replace("$this->n + 1", "$this->n + 2");
    let property = body.replace(
        "public int $n = 1;",
        "public int $m = 0;\n    public int $n = 1;",
    );
    let signature = ORACLE_B.replace("two(A $a)", "two(A $a, int $x = 0)");
    let lent = lends.replace("return $key;", "return $key . \"!\";");
    // A comment line above a method moves every line below it, and no function's code.
    let comment = property.replace(
        "    public function one()",
        "    // Adds two.\n    public function one()",
    );
    for (name, text) in [
        ("a.nvs", &body),
        ("a.nvs", &property),
        ("a.nvs", &comment),
        ("b.nvs", &signature),
        ("c.nvs", &lent),
    ] {
        // Every edit moves a file's text, so it owes store writes, and they follow the reply.
        let stored = reloaded.said().matches("program stored").count();
        reloaded.edit_and_reload(name, text);
        reloaded.stored_after(stored);
    }
    assert_eq!(reloaded.get(), "3one!");
    let kept = store_entries(reloaded.data.path());
    // The code names its source files' paths, so the fresh server compiles in the same folder.
    // Dropping the first server stops it and removes that folder first.
    drop(reloaded);

    let last = [
        ("a.nvs", comment.as_str()),
        ("b.nvs", &signature),
        ("c.nvs", &lent),
        ("app.nvs", &app),
    ]
    .map(|(name, text)| (name.to_owned(), text.to_owned()));
    let fresh = Served::start_over("oracle", &keeping(), &last);
    assert_eq!(fresh.get(), "3one!");
    let compiled = store_entries(fresh.data.path());
    assert!(!compiled.is_empty(), "the fresh server wrote its entries");
    let differs: Vec<&String> = compiled.difference(&kept).collect();
    assert!(
        differs.is_empty(),
        "these entries of a fresh compile were never written by the reloaded server: {differs:?}"
    );
}

/// The box `C::touch` is given, and the entry over the three files.
const CHAIN_APP: &str = "<?nvs\nrequire './b.nvs';\nrequire './c.nvs';\nclass Box {\n    public int $n = 1;\n}\necho B::run(new Box());\n";
/// `B::run` calls `C::touch` and then reads the property `C::touch` may write.
const CHAIN_B: &str = "<?nvs\nclass B {\n    public static function run(Box $b): int {\n        return C::touch($b) + $b->n;\n    }\n}\n";
/// `C::touch` writes nothing. Its edit writes `$b->n`, so its effect summary moves.
const CHAIN_C: &str = "<?nvs\nclass C {\n    public static function touch(Box $b): int {\n        return 1;\n    }\n}\n";

/// The three files of the chain, with `c` as `c.nvs`.
fn chain(c: &str) -> [(String, String); 3] {
    [("b.nvs", CHAIN_B), ("c.nvs", c), ("app.nvs", CHAIN_APP)]
        .map(|(name, text)| (name.to_owned(), text.to_owned()))
}

/// [`CHAIN_C`] after the edit that writes `$b->n`.
fn chain_writes() -> String {
    CHAIN_C.replace("return 1;", "$b->n = 5;\n        return 1;")
}

/// A server over [`chain`] that took the edit of `C::touch`'s body that moves its summary, once
/// its store writes are made, and the store's records as the first compile wrote them.
fn chain_after_a_callee_edit(case: &str) -> (Served, std::collections::BTreeMap<String, Vec<u8>>) {
    let served = Served::start_over(case, &keeping(), &chain(CHAIN_C));
    assert_eq!(served.get(), "2");
    let first = store_files(served.data.path(), b"NVSR");
    let stored = served.said().matches("program stored").count();
    served.edit_and_reload("c.nvs", &chain_writes());
    served.stored_after(stored);
    assert_eq!(served.get(), "6");
    (served, first)
}

/// The paths among `before` whose bytes in `data`'s store are other bytes now.
fn rewritten(data: &Path, before: &std::collections::BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let now = store_files(data, b"NVSR");
    before
        .iter()
        .filter(|(path, bytes)| now.get(*path).is_some_and(|was| was != *bytes))
        .map(|(path, _)| path.clone())
        .collect()
}

/// A compile that lowers a file again replaces the part the store has under that file's key.
/// The edit of `C::touch` moves its summary, so the reload lowers the whole program. `B`'s key
/// and the entry's key do not move, and their parts are written again, with the program's part.
// covers: tools:server/nvs-serve
#[test]
fn a_part_lowered_again_replaces_the_stored_one() {
    let (served, first) = chain_after_a_callee_edit("replace");
    let replaced = rewritten(served.data.path(), &first);
    assert_eq!(
        replaced.len(),
        3,
        "`B`'s part, the entry's part and the program's part are replaced: {replaced:?}"
    );
}

/// A start whose store holds parts lowered against another summary of a callee lowers the whole
/// program. The test puts back the parts the first compile wrote, beside the part of the edited
/// `C`, and starts on that mixed set. The reload also wrote the program's manifest, which would
/// let the start take the whole program and read no part, so the test deletes it. The start
/// lowers all three files.
// covers: tools:server/nvs-serve
#[test]
fn a_stored_part_that_assumed_other_callees_is_lowered_again() {
    let (served, first) = chain_after_a_callee_edit("mixed");
    let data = Arc::clone(&served.data);
    let replaced = rewritten(data.path(), &first);
    drop(served);
    for path in &replaced {
        std::fs::write(data.path().join(path), &first[path]).expect("the store takes a file");
    }
    let manifests = store_files(data.path(), b"NVSM");
    assert!(
        !manifests.is_empty(),
        "the reload stored the program's manifest"
    );
    for path in manifests.keys() {
        std::fs::remove_file(data.path().join(path)).expect("the store's manifest is deleted");
    }

    let restarted = Served::start_on("mixed", &keeping(), &chain(&chain_writes()), data);
    assert_eq!(restarted.get(), "6");
    let said = restarted.said();
    let loaded = said
        .lines()
        .find(|line| line.contains("program loaded"))
        .unwrap_or_else(|| panic!("a `program loaded` record: {said}"));
    assert_eq!(count(loaded, "lowered"), 3, "the record: {loaded}");
}

/// Every file under `data`'s store, by its path under `data`.
fn store_names(data: &Path) -> std::collections::BTreeSet<String> {
    ["NVSE", "NVSL", "NVSH", "NVSC", "NVSR"]
        .iter()
        .flat_map(|magic| {
            let magic: &[u8; 4] = magic.as_bytes().try_into().expect("a magic is four bytes");
            store_files(data, magic).into_keys()
        })
        .collect()
}

/// A run with in-place changes off lowers and compiles other code from the same source, so it
/// stores everything under another environment. Two servers over one tree, one of them with
/// `NOVIS_NO_IN_PLACE` set, write no file under the same key.
// covers: tools:server/nvs-serve
#[test]
fn a_run_with_no_in_place_shares_no_part_with_a_run_that_has_it() {
    let without = Served::start_with(
        "no-in-place",
        &keeping(),
        &chain(CHAIN_C),
        &[("NOVIS_NO_IN_PLACE", "1")],
    );
    assert_eq!(without.get(), "2");
    let off = store_names(without.data.path());
    drop(without);
    let with = Served::start_over("no-in-place", &keeping(), &chain(CHAIN_C));
    assert_eq!(with.get(), "2");
    let on = store_names(with.data.path());
    assert!(
        !off.is_empty(),
        "the run without in-place changes stored its records"
    );
    let shared: Vec<&String> = off.intersection(&on).collect();
    assert!(shared.is_empty(), "both runs wrote these files: {shared:?}");
}

/// A server that restarts after a body edit moved a callee's effect summary starts from the
/// stored lowered parts, and those must be the parts a full compile of the same tree writes.
/// Every lowered part and record is a file of the store's record kind, `NVSR`. A file under one
/// key holds the same bytes in both stores, or the restart links a part lowered against the
/// callee's old summary.
// covers: tools:server/nvs-serve
#[test]
fn a_restart_after_a_callee_edit_runs_what_a_full_compile_gives() {
    let (served, _) = chain_after_a_callee_edit("restart");
    let data = Arc::clone(&served.data);
    let writes = chain_writes();
    drop(served);

    let restarted = Served::start_on("restart", &keeping(), &chain(&writes), data);
    assert_eq!(restarted.get(), "6");
    let kept = store_files(restarted.data.path(), b"NVSR");
    drop(restarted);

    let fresh = Served::start_over("restart", &keeping(), &chain(&writes));
    // A first compile writes the store before its `program loaded` record, so before it serves.
    assert_eq!(fresh.get(), "6");
    let compiled = store_files(fresh.data.path(), b"NVSR");
    assert!(!compiled.is_empty(), "the fresh server wrote its parts");
    let differs: Vec<&String> = compiled
        .iter()
        .filter(|(name, bytes)| kept.get(*name).is_some_and(|was| was != *bytes))
        .map(|(name, _)| name)
        .collect();
    assert!(
        differs.is_empty(),
        "the restarted server's store has other bytes under these keys: {differs:?}"
    );
}

/// The second half of the oracle, for one more kind of edit. A server over `tree`, whose entry
/// prints `first`, takes the edit of `name` to `edited` and then prints `last`. A server
/// restarted on its data folder prints `last` too. A third server then compiles the edited
/// tree from nothing. Every source-file entry it writes must be one the reloaded server wrote,
/// and every part and record it writes must hold the bytes the restarted server's store has
/// under that key.
fn equals_a_fresh_compile_after(
    case: &str,
    tree: &[(&str, &str)],
    (name, edited): (&str, &str),
    first: &str,
    last: &str,
) {
    let owned = |files: &[(&str, &str)]| -> Vec<(String, String)> {
        files
            .iter()
            .map(|(file, text)| ((*file).to_owned(), (*text).to_owned()))
            .collect()
    };
    let before = owned(tree);
    let after: Vec<(String, String)> = before
        .iter()
        .map(|(file, text)| {
            let text = if file == name { edited } else { text.as_str() };
            (file.clone(), text.to_owned())
        })
        .collect();

    let reloaded = Served::start_over(case, &keeping(), &before);
    assert_eq!(reloaded.get(), first, "{case}: before the edit");
    let stored = reloaded.said().matches("program stored").count();
    reloaded.edit_and_reload(name, edited);
    reloaded.stored_after(stored);
    assert_eq!(reloaded.get(), last, "{case}: after the reload");
    let kept = store_entries(reloaded.data.path());
    let data = Arc::clone(&reloaded.data);
    // The code names its source files' paths, so every server of a case serves one folder.
    // Dropping a server stops it and removes that folder first.
    drop(reloaded);

    let restarted = Served::start_on(case, &keeping(), &after, data);
    assert_eq!(restarted.get(), last, "{case}: after the restart");
    let parts = store_files(restarted.data.path(), b"NVSR");
    drop(restarted);

    let fresh = Served::start_over(case, &keeping(), &after);
    assert_eq!(fresh.get(), last, "{case}: a fresh compile");
    let compiled = store_entries(fresh.data.path());
    assert!(
        !compiled.is_empty(),
        "{case}: the fresh server wrote its entries"
    );
    let differs: Vec<&String> = compiled.difference(&kept).collect();
    assert!(
        differs.is_empty(),
        "{case}: these entries of a fresh compile were never written by the reloaded server: {differs:?}"
    );
    let fresh_parts = store_files(fresh.data.path(), b"NVSR");
    let moved: Vec<&String> = fresh_parts
        .iter()
        .filter(|(key, bytes)| parts.get(*key).is_some_and(|was| was != *bytes))
        .map(|(key, _)| key)
        .collect();
    assert!(
        moved.is_empty(),
        "{case}: the restarted server's store has other bytes under these keys: {moved:?}"
    );
}

/// A case added to an enum while another file has a `match` over it. The new case moves the
/// integer of each case after it.
// covers: tools:server/nvs-reload
#[test]
fn the_oracle_holds_after_an_enum_case_is_added() {
    let colors = "<?nvs\nenum Color { Red, Green }\n";
    let names = "<?nvs\nclass M {\n    public static function name(Color $c): string {\n        return match ($c) {\n            Color::Red => 'red',\n            Color::Green => 'green',\n            default => 'other',\n        };\n    }\n}\n";
    let app = "<?nvs\nrequire './e.nvs';\nrequire './m.nvs';\necho M::name(Color::Green);\n";
    equals_a_fresh_compile_after(
        "oracle-enum",
        &[("e.nvs", colors), ("m.nvs", names), ("app.nvs", app)],
        ("e.nvs", "<?nvs\nenum Color { Red, Blue, Green }\n"),
        "green",
        "green",
    );
}

/// A class constant's value moves, and another file reads it.
// covers: tools:server/nvs-reload
#[test]
fn the_oracle_holds_after_a_class_constant_changes() {
    let limit = "<?nvs\nclass K {\n    public const int LIMIT = 1;\n}\n";
    let user = "<?nvs\nclass U {\n    public static function get(): int {\n        return K::LIMIT + 1;\n    }\n}\n";
    let app = "<?nvs\nrequire './k.nvs';\nrequire './u.nvs';\necho U::get();\n";
    equals_a_fresh_compile_after(
        "oracle-constant",
        &[("k.nvs", limit), ("u.nvs", user), ("app.nvs", app)],
        ("k.nvs", &limit.replace("= 1;", "= 5;")),
        "2",
        "6",
    );
}

/// A class gets another parent, and the entry calls a method it inherits.
// covers: tools:server/nvs-reload
#[test]
fn the_oracle_holds_after_a_parent_class_changes() {
    let parents = "<?nvs\nclass P {\n    public function hi(): string {\n        return 'p';\n    }\n}\nclass Q {\n    public function hi(): string {\n        return 'q';\n    }\n}\n";
    let child = "<?nvs\nclass C extends P\n{}\n";
    let app = "<?nvs\nrequire './p.nvs';\nrequire './c.nvs';\nC $c = new C();\necho $c->hi();\n";
    equals_a_fresh_compile_after(
        "oracle-parent",
        &[("p.nvs", parents), ("c.nvs", child), ("app.nvs", app)],
        ("c.nvs", &child.replace("extends P", "extends Q")),
        "p",
        "q",
    );
}

/// An attribute's argument moves, and another file reads the attribute back.
// covers: tools:server/nvs-reload
#[test]
fn the_oracle_holds_after_an_attribute_argument_changes() {
    let tagged = "<?nvs\nattribute Tag on class { name: string }\n\n#[Tag(name: 'news')]\nclass Article\n{}\n";
    let reader = "<?nvs\nclass R {\n    public static function first(): string {\n        var $tags = Core\\Attributes::all<Tag>(Article::constructor);\n        foreach ($tags as var $tag) {\n            return $tag->name;\n        }\n        return '';\n    }\n}\n";
    let app = "<?nvs\nrequire './t.nvs';\nrequire './r.nvs';\necho R::first();\n";
    equals_a_fresh_compile_after(
        "oracle-attribute",
        &[("t.nvs", tagged), ("r.nvs", reader), ("app.nvs", app)],
        ("t.nvs", &tagged.replace("'news'", "'sport'")),
        "news",
        "sport",
    );
}

/// `A` calls `B` and `B` calls `C`, and only `C`'s body changes. The edit writes the property
/// both callers read after the call, so the summary moves through `B` to `A`.
// covers: tools:server/nvs-reload
#[test]
fn the_oracle_holds_after_the_end_of_a_call_chain_changes() {
    let a = "<?nvs\nclass A {\n    public static function run(Box $b): int {\n        return B::mid($b) + $b->n;\n    }\n}\n";
    let b = "<?nvs\nclass B {\n    public static function mid(Box $b): int {\n        return C::leaf($b) + $b->n;\n    }\n}\n";
    let c = "<?nvs\nclass C {\n    public static function leaf(Box $b): int {\n        return 1;\n    }\n}\n";
    let app = "<?nvs\nrequire './a.nvs';\nrequire './b.nvs';\nrequire './c.nvs';\nclass Box {\n    public int $n = 1;\n}\necho A::run(new Box());\n";
    equals_a_fresh_compile_after(
        "oracle-call-chain",
        &[("a.nvs", a), ("b.nvs", b), ("c.nvs", c), ("app.nvs", app)],
        (
            "c.nvs",
            &c.replace("return 1;", "$b->n = 5;\n        return 1;"),
        ),
        "3",
        "11",
    );
}

/// The body of an anonymous function moves, and the entry calls the function.
// covers: tools:server/nvs-reload
#[test]
fn the_oracle_holds_after_an_anonymous_functions_body_changes() {
    let maker = "<?nvs\nclass F {\n    public static function make(): callable {\n        return fn(int $x): int => $x + 1;\n    }\n}\n";
    let app = "<?nvs\nrequire './f.nvs';\ncallable $f = F::make();\necho $f(1) as int;\n";
    equals_a_fresh_compile_after(
        "oracle-closure",
        &[("f.nvs", maker), ("app.nvs", app)],
        ("f.nvs", &maker.replace("$x + 1", "$x + 3")),
        "2",
        "4",
    );
}

/// A body edit rebuilds no class descriptor: the record's `descriptors` counts the classes whose
/// descriptor the compile built again.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_rebuilds_no_class_descriptor() {
    let served = Served::start("descriptors", &keeping());
    let record = served.edit_and_reload("a.nvs", A_BODY);
    assert_eq!(count(&record, "descriptors"), 0, "the record: {record}");
}

/// A property edit rebuilds the descriptor of the class it is in, and no other.
// covers: tools:server/nvs-reload
#[test]
fn a_property_edit_rebuilds_only_its_classs_descriptor() {
    let tree = [
        ("a.nvs", ORACLE_A),
        ("b.nvs", ORACLE_B),
        ("app.nvs", ORACLE_APP),
    ]
    .map(|(name, text)| (name.to_owned(), text.to_owned()));
    let served = Served::start_over("descriptors-property", &keeping(), &tree);
    let property = ORACLE_A.replace(
        "public int $n = 1;",
        "public int $m = 0;\n    public int $n = 1;",
    );
    let record = served.edit_and_reload("a.nvs", &property);
    assert_eq!(count(&record, "descriptors"), 1, "`A` alone: {record}");
}

/// Under `incremental`, a body edit places the code of its own file alone. The record's `code`
/// counts the bytes of code the new version runs, its own and shared, and `placed` is a small
/// part of it.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_places_only_its_own_file() {
    let served = Served::start_over("placed", &keeping(), &generated_program(SIZE));
    let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
    assert!(
        count(&record, "placed") * 4 < count(&record, "code"),
        "one file of {SIZE} is placed: {record}"
    );
    assert_eq!(served.get(), sum_with(9));
}

/// A reload after a body edit copies no piece of code it reuses: each reused function keeps its
/// name and its key, so the new version shares the piece the last one held. The count is the
/// same at 20 and 80 files.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_copies_no_reused_piece() {
    for size in [20, 80] {
        let served = Served::start_over(
            &format!("copied-{size}"),
            &keeping(),
            &generated_program(size),
        );
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        assert_eq!(
            count(&record, "copied"),
            0,
            "the reused pieces copied at {size} files: {record}"
        );
    }
}

/// A reload after a body edit writes the rows of placement's name maps and of the call table
/// for its own file alone: the lines and addresses of its functions, and their call-table rows.
/// The count is the same at 20 and 80 files.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_rebuilds_only_its_own_files_maps_and_call_table_rows() {
    let rows = [20, 80].map(|size| {
        let served = Served::start_over(
            &format!("rows-{size}"),
            &keeping(),
            &generated_program(size),
        );
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        (count(&record, "rows"), record)
    });
    assert_eq!(
        rows[0].0, rows[1].0,
        "the rows written at 20 files: {}\nand at 80 files: {}",
        rows[0].1, rows[1].1
    );
}

/// A reload after a body edit builds the class descriptors of its own file alone, and shares
/// every other class's with the last version. The program's exception classes inherit a
/// constructor the compiler writes, which has no source file and is lowered every round, and
/// they are shared too. The count is the same at 20 and 80 files, and no compile runs again.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_builds_only_its_own_files_class_descriptors() {
    let described = [20, 80].map(|size| {
        let mut files = generated_program(size);
        let mut app = files.pop().expect("the program has its entry").1;
        for n in 0..size {
            files.push((
                format!("e{n}.nvs"),
                format!("<?nvs\nclass E{n} extends Throwable {{\n}}\n"),
            ));
            app = app.replacen("<?nvs\n", &format!("<?nvs\nrequire './e{n}.nvs';\n"), 1);
        }
        files.push(("app.nvs".to_owned(), app));
        let served = Served::start_over(&format!("described-{size}"), &keeping(), &files);
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        assert_eq!(served.get(), ((0..size).sum::<usize>() - 7 + 9).to_string());
        assert_eq!(count(&record, "retried"), 0, "the record: {record}");
        (count(&record, "described"), record)
    });
    assert_eq!(
        described[0].0, described[1].0,
        "the descriptors built at 20 files: {}\nand at 80 files: {}",
        described[0].1, described[1].1
    );
}

/// Two versions of a program share every unchanged file's code. The record's `shared` counts the
/// bytes of code the new version shares with the one before, so `shared` and `placed` add up to
/// `code`.
// covers: tools:server/nvs-reload
#[test]
fn two_versions_share_every_unchanged_files_code() {
    let served = Served::start_over("shared", &keeping(), &generated_program(SIZE));
    let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
    let [shared, placed, code] = [
        count(&record, "shared"),
        count(&record, "placed"),
        count(&record, "code"),
    ];
    assert!(shared > 0, "the unchanged files are shared: {record}");
    assert_eq!(shared + placed, code, "the record: {record}");
}

/// A file's code is freed when the last version that uses it ends. The record's `mappings`
/// counts the code mappings the process holds. After many edits of one file it holds one per
/// file of the program, and at most two more: the edited file's code in the version kept for an
/// undo, and in the one a request may still run.
///
/// Each core frees the unit it replaced in a task the swap wakes, and the record is written at
/// the swap. On a loaded host that task may not have run yet, so one record can count a version
/// a core is about to free. After the first six edits, the test edits again until a record is
/// within the bound, at most six more times. A leak keeps one more mapping per edit, so no
/// record of a leaking server is ever within the bound.
// covers: tools:server/nvs-reload
#[test]
fn a_shared_file_is_freed_when_its_last_version_ends() {
    let served = Served::start_over("freed", &keeping(), &generated_program(SIZE));
    let bound = SIZE + 1 + 2;
    let mut record = String::new();
    for value in 10..22 {
        record = served.edit_and_reload("c7.nvs", &generated_class(7, value));
        assert_eq!(served.get(), sum_with(value));
        if value >= 15 && count(&record, "mappings") <= bound {
            return;
        }
    }
    panic!("the old versions' code of `c7.nvs` is freed: {record}");
}

/// A production server keeps `incremental` off. It places a reload's code in one mapping with
/// direct calls, so `placed` is the whole program's code.
// covers: tools:server/nvs-reload
#[test]
fn a_production_server_places_one_mapping_with_direct_calls() {
    let config =
        format!("[mode]\ndefault = \"production\"\n\n[log]\nformat = \"json\"\n\n{HOURLY}");
    let served = Served::start_over("placed-production", &config, &generated_program(SIZE));
    let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
    assert_eq!(
        count(&record, "placed"),
        count(&record, "code"),
        "the record: {record}"
    );
    assert_eq!(count(&record, "shared"), 0, "the record: {record}");
    assert_eq!(served.get(), sum_with(9));
}

/// Library file `n` of a generated program: one class with one method that returns `n`.
fn generated_class(n: usize, value: usize) -> String {
    format!(
        "<?nvs\nclass C{n} {{\n    public static function value(): int {{\n        return {value};\n    }}\n}}\n"
    )
}

/// A program of `size` library files and the entry that requires each and calls its method.
fn generated_program(size: usize) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = (0..size)
        .map(|n| (format!("c{n}.nvs"), generated_class(n, n)))
        .collect();
    let mut app = String::from("<?nvs\n");
    for n in 0..size {
        app.push_str(&format!("require './c{n}.nvs';\n"));
    }
    app.push_str("int $sum = 0;\n");
    for n in 0..size {
        app.push_str(&format!("$sum += C{n}::value();\n"));
    }
    app.push_str("echo $sum;\n");
    files.push(("app.nvs".to_owned(), app));
    files
}

/// The work of a reload after a body edit does not grow with the program: at 110, 220 and 440
/// files, it checks, lowers and emits one file's work, compiles one function, writes one
/// source-file entry, and places the same bytes.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_costs_the_same_work_at_every_program_size() {
    let mut placed_at = Vec::new();
    for size in [110, 220, 440] {
        let served = Served::start_over(
            &format!("size-{size}"),
            &keeping(),
            &generated_program(size),
        );
        // `C7::value` returns 7, and the edit makes it return 9: the same lines, a new body.
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        let work = [
            count(&record, "checked"),
            count(&record, "lowered"),
            count(&record, "emitted"),
            count(&record, "compiled"),
            count(&record, "written"),
        ];
        assert_eq!(
            work,
            [1, 1, 1, 1, 1],
            "checked, lowered, emitted, compiled and written at {size} files: {record}"
        );
        // Every other file's code is the last version's: one file is placed, and the version
        // has a mapping for every file.
        assert!(
            count(&record, "placed_files") == 1 && count(&record, "mappings") > size,
            "every other file's code is shared at {size} files: {record}"
        );
        placed_at.push((size, count(&record, "placed")));
    }
    assert!(
        placed_at.windows(2).all(|pair| pair[0].1 == pair[1].1),
        "the bytes placed, by program size: {placed_at:?}"
    );
}

/// A reload after a body edit hashes the text of the file it changed, once, and no other file's:
/// the kept texts carry their hashes. The count is the same at 20 and 80 files.
///
/// The server validates by `mtime`. Under `validate = "hash"` the compare before the swap reads
/// and hashes every traced file, as the reload rule says, and those hashes are counted too.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_hashes_only_the_file_it_changed() {
    let by_stamp = keeping().replace("validate = \"hash\"", "validate = \"mtime\"");
    for size in [20, 80] {
        let served = Served::start_over(
            &format!("hashed-{size}"),
            &by_stamp,
            &generated_program(size),
        );
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        assert_eq!(
            count(&record, "hashed"),
            1,
            "the texts hashed at {size} files: {record}"
        );
    }
}

/// A reload after a body edit resolves no entry, looks up no grant table and checks no package:
/// the edit moved no `require`, no `autoload` probe, no listed directory and no `package.toml`.
/// The count is the same at 20 and 80 files.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_resolves_no_entry_and_checks_no_package() {
    for size in [20, 80] {
        let served = Served::start_over(
            &format!("front-{size}"),
            &keeping(),
            &generated_program(size),
        );
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        let work = [
            count(&record, "entries"),
            count(&record, "grants"),
            count(&record, "packages"),
        ];
        assert_eq!(
            work,
            [0, 0, 0],
            "entries, grants and packages at {size} files: {record}"
        );
    }
}

/// A reload after a body edit takes the rows of the file it changed into the program's
/// surfaces, and no other file's. The count is the same at 20 and 80 files.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_builds_the_surfaces_of_its_own_file_alone() {
    for size in [20, 80] {
        let served = Served::start_over(
            &format!("surfaces-{size}"),
            &keeping(),
            &generated_program(size),
        );
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        assert!(
            count(&record, "surfaces") <= 1,
            "the files whose rows were built at {size} files: {record}"
        );
    }
}

/// A reload after a body edit builds no class layout, in the front end or in the code
/// generator: the edit moved no property, method signature, constant or `extends`, so every
/// class keeps its layout. The count is the same at 20 and 80 files.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_rebuilds_no_class_layout() {
    for size in [20, 80] {
        let served = Served::start_over(
            &format!("layouts-{size}"),
            &keeping(),
            &generated_program(size),
        );
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        assert_eq!(
            count(&record, "layouts"),
            0,
            "the class layouts built at {size} files: {record}"
        );
    }
}

/// A reload after a body edit declares to the code generator the functions it emits and the
/// functions they call, and no other. `C7::value` calls nothing, so the edit declares at most
/// it and its file's script frame, at 20 and at 80 files.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_declares_only_the_functions_it_emits_and_their_callees() {
    for size in [20, 80] {
        let served = Served::start_over(
            &format!("declared-{size}"),
            &keeping(),
            &generated_program(size),
        );
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        assert!(
            count(&record, "declared") <= 2,
            "the functions declared at {size} files: {record}"
        );
    }
}

/// A reload after a body edit copies no lowered part of a file it reuses: the link shares each
/// one. The count is the same at 20 and 80 files.
// covers: tools:server/nvs-reload
#[test]
fn a_body_edit_clones_no_reused_lowered_part() {
    for size in [20, 80] {
        let served = Served::start_over(
            &format!("cloned-{size}"),
            &keeping(),
            &generated_program(size),
        );
        let record = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
        assert_eq!(
            count(&record, "cloned"),
            0,
            "the reused lowered parts copied at {size} files: {record}"
        );
    }
}

/// How many library files the burst and watch cases below generate.
const SIZE: usize = 20;

/// What [`generated_program`] of [`SIZE`] files prints once `C7::value` returns `seven`.
fn sum_with(seven: usize) -> String {
    ((0..SIZE).sum::<usize>() - 7 + seven).to_string()
}

/// A development server's configuration with its log in JSON, which a file change reaches
/// without `settle`'s wait. `freq` is `revalidate_freq`, the interval of the timed check.
fn watching(freq: &str) -> String {
    format!(
        "[mode]\ndefault = \"development\"\n\n[log]\nformat = \"json\"\n\n\
         [opcache]\nvalidate = \"hash\"\nrevalidate_freq = \"{freq}\"\nsettle = \"0s\"\n\n\
         [server]\ndrain_timeout = \"5s\"\n"
    )
}

/// Writes `edits` edits of `c7.nvs` in a row, the last making `C7::value` return `last`, and
/// starts one `nvs reload` after each without waiting for it. Then it waits for every reload.
fn burst(served: &Served, edits: usize, last: usize) {
    let reloads: Vec<Child> = (0..edits)
        .map(|edit| {
            let value = last + 1 + edit - edits;
            write_file(&served.dir.join("c7.nvs"), &generated_class(7, value));
            served.reload()
        })
        .collect();
    for reload in reloads {
        served.reloaded(reload);
    }
}

/// `rule:config/a-reload-command-checks-now-and-waits`: every reload of a burst replies, the
/// server ends serving the last edit, and each compile that ended checked at most the edited
/// file and compiled only the one edited function. A compile the burst stopped writes no
/// record. The case counts and never times.
// covers: tools:server/nvs-reload
#[test]
fn a_burst_of_edits_and_reloads_ends_serving_the_last_edit() {
    let served = Served::start_over("burst", &keeping(), &generated_program(SIZE));
    assert_eq!(served.get(), sum_with(7));
    let before = served.records().len();
    for round in 1..=4 {
        let last = 100 * round + 5;
        burst(&served, 5, last);
        assert_eq!(
            served.get(),
            sum_with(last),
            "round {round} does not serve its last edit"
        );
    }
    let records = served.records();
    assert!(records.len() > before, "no burst swapped the program");
    // A compile after a stopped one checks no file where the stopped compile already checked
    // the edit, because it reuses that check. Where the stopped compile got as far as the code
    // of the same text, the next compile does no work at all and reuses every function: less
    // work for the same result (`rule:programs/less-work-is-taken`, the user's `d30`). Every
    // record names the whole program, so `compiled` and `reused` add up to the same number.
    let functions = count(&records[before], "compiled") + count(&records[before], "reused");
    for record in &records[before..] {
        let work = [
            count(record, "checked"),
            count(record, "lowered"),
            count(record, "emitted"),
            count(record, "compiled"),
            count(record, "placed"),
        ];
        let reused_all = work == [0; 5];
        assert!(
            reused_all || (count(record, "checked") <= 1 && count(record, "compiled") == 1),
            "a compile of the burst did more than its edit: {record}"
        );
        assert_eq!(
            count(record, "compiled") + count(record, "reused"),
            functions,
            "every record counts the whole program: {record}"
        );
    }
}

/// A compile the burst stopped frees its code: once the burst is over, the process maps as
/// many compiled units as it did after one quiet reload. The `program reloaded` record's
/// `mapped` counts them.
// covers: tools:server/nvs-reload
#[test]
fn a_stopped_compile_leaves_no_mapped_code_behind() {
    let served = Served::start_over("mapped", &keeping(), &generated_program(SIZE));
    assert_eq!(served.get(), sum_with(7));
    let quiet = served.edit_and_reload("c7.nvs", &generated_class(7, 8));
    for round in 1..=4 {
        burst(&served, 5, 100 * round + 5);
    }
    let after = served.edit_and_reload("c7.nvs", &generated_class(7, 9));
    assert_eq!(
        count(&after, "mapped"),
        count(&quiet, "mapped"),
        "the bursts left code mapped: {quiet} then {after}"
    );
    assert_eq!(served.get(), sum_with(9));
}

/// `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s development watcher: a
/// saved file is compiled although the timed check runs once an hour and nobody runs
/// `nvs reload`, so only the file system's event can have started the compile.
// covers: tools:server/nvs-serve
#[test]
fn a_saved_file_is_compiled_without_waiting_for_the_interval() {
    let served = Served::start_over("watched", &watching("1h"), &generated_program(SIZE));
    assert_eq!(served.get(), sum_with(7));
    let before = served.records().len();
    write_file(&served.dir.join("c7.nvs"), &generated_class(7, 9));
    // An event is a hint, so a late one, such as FSEvents' for the temporary file, may start a
    // check before the rename. That check finds nothing new and reuses every function. The
    // save's own check is the first record that compiles anything.
    let mut seen = before;
    let record = 'found: loop {
        served.record_after(seen);
        let records = served.records();
        for record in &records[seen..] {
            if count(record, "compiled") > 0 {
                break 'found record.clone();
            }
            assert_eq!(
                count(record, "checked") + count(record, "lowered") + count(record, "emitted"),
                0,
                "a check before the save's own did work: {record}"
            );
        }
        seen = records.len();
    };
    assert_eq!(count(&record, "compiled"), 1, "the record: {record}");
    assert_eq!(served.get(), sum_with(9));
}

/// A development server whose watch cannot be set logs one line that names the timed check,
/// and a saved file still reaches it through that check. `NVS_TEST_WATCH_FAILS` makes every
/// watch fail, in a debug build alone, so the test is compiled in a debug build alone.
// covers: tools:server/nvs-serve
#[cfg(debug_assertions)]
#[test]
fn a_watch_that_cannot_be_set_falls_back_to_the_timed_pass() {
    let served = Served::start_with(
        "unwatched",
        &watching("1s"),
        &generated_program(SIZE),
        &[("NVS_TEST_WATCH_FAILS", "1")],
    );
    assert_eq!(served.get(), sum_with(7));
    let before = served.records().len();
    write_file(&served.dir.join("c7.nvs"), &generated_class(7, 9));
    served.record_after(before);
    assert_eq!(served.get(), sum_with(9));
    let said = served.said();
    let fallback: Vec<&str> = said
        .lines()
        .filter(|line| line.contains("watch") && line.contains("revalidate_freq"))
        .collect();
    assert_eq!(fallback.len(), 1, "one line names the timed check: {said}");
}
